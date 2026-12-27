//! Real RS256 tokens against the production verifier.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

use std::path::Path;

use homelab_auth::{
    AuthConfig, AuthError, AuthenticatedUser, Authenticator, ConfigError, IssuerConfig,
    testing::EphemeralIssuer,
};
use homelab_state_core::{HomelabState, model::UserRole};
use http::{HeaderMap, HeaderValue, StatusCode};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};

const CLOUDFLARE: &str = "cf-access-jwt-assertion";
const PROXY: &str = "x-auth-request-access-token";

struct Setup {
    cloudflare: EphemeralIssuer,
    pocket_id: EphemeralIssuer,
    authenticator: Authenticator,
    state: HomelabState,
}

fn fixtures() -> HomelabState {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/valid");
    HomelabState::load(&root).unwrap()
}

fn config(state: &HomelabState) -> AuthConfig {
    AuthConfig::from_lookup(&state.system, |name| match name {
        "CF_ACCESS_AUD" => Some("cf-aud-tag".into()),
        "OIDC_CLIENT_ID" => Some("settings-client".into()),
        _ => None,
    })
    .unwrap()
}

fn setup() -> Setup {
    let state = fixtures();
    let config = config(&state);
    // Same key ID on purpose: keys must be kept apart by issuer.
    let cloudflare = EphemeralIssuer::generate(config.cloudflare.clone()).unwrap();
    let pocket_id = EphemeralIssuer::generate(config.pocket_id.clone()).unwrap();
    Setup {
        authenticator: Authenticator::with_sources(
            &config,
            cloudflare.source().unwrap(),
            pocket_id.source().unwrap(),
        ),
        cloudflare,
        pocket_id,
        state,
    }
}

impl Setup {
    async fn send(&self, headers: &[(&'static str, &str)]) -> Result<AuthenticatedUser, AuthError> {
        let headers: HeaderMap = headers
            .iter()
            .map(|(name, value)| {
                (
                    http::HeaderName::from_static(name),
                    HeaderValue::from_str(value).unwrap(),
                )
            })
            .collect();
        self.authenticator
            .authenticate(&headers, &self.state.access)
            .await
    }

    #[track_caller]
    fn assert_rejected(result: Result<AuthenticatedUser, AuthError>, status: StatusCode) {
        let error = result.expect_err("must be rejected");
        assert_eq!(error.status(), status, "{error}");
    }
}

fn with(mut claims: Value, key: &str, value: Value) -> Value {
    claims[key] = value;
    claims
}

fn without(mut claims: Value, key: &str) -> Value {
    claims.as_object_mut().unwrap().remove(key).unwrap();
    claims
}

#[test]
fn issuers_are_derived_from_system_json() {
    let state = fixtures();
    let config = config(&state);
    assert_eq!(
        config.cloudflare_jwks_url,
        "https://your-team.cloudflareaccess.com/cdn-cgi/access/certs"
    );
    assert_eq!(
        config.cloudflare,
        IssuerConfig {
            issuer: "https://your-team.cloudflareaccess.com".into(),
            audience: "cf-aud-tag".into(),
        }
    );
    assert_eq!(
        config.pocket_id_jwks_url,
        "https://id.family.com/.well-known/jwks.json"
    );
    assert_eq!(config.pocket_id.issuer, "https://id.family.com");

    // An empty audience must be a startup error, not a wildcard.
    let error = AuthConfig::from_lookup(&state.system, |_| Some(String::new())).unwrap_err();
    assert!(matches!(error, ConfigError::Missing("CF_ACCESS_AUD")));
}

#[tokio::test]
async fn valid_tokens_from_both_issuers() {
    let setup = setup();
    let token = setup.cloudflare.token("Stefan@Family.com").unwrap();
    let user = setup.send(&[(CLOUDFLARE, &token)]).await.unwrap();
    assert_eq!(user.user_id.as_str(), "stefan");
    assert_eq!(user.email, "stefan@family.com");
    assert!(user.is_admin() && user.require_admin().is_ok());

    let token = setup.pocket_id.token("mom@family.com").unwrap();
    let bearer = format!("Bearer {token}");
    for header in [(PROXY, token.as_str()), ("authorization", &bearer)] {
        let user = setup.send(&[header]).await.unwrap();
        assert_eq!(user.user_id.as_str(), "mom");
        assert_eq!(user.role, UserRole::User);
        assert_eq!(user.features, setup.state.access.users["mom"].features);
        assert_eq!(user.groups, setup.state.access.users["mom"].groups);
        assert_eq!(
            user.require_admin().unwrap_err().status(),
            StatusCode::FORBIDDEN
        );
    }
}

#[tokio::test]
async fn user_is_stored_in_the_request_extensions() {
    let setup = setup();
    let request = |token: &str| {
        http::Request::builder()
            .header(CLOUDFLARE, token)
            .body(())
            .unwrap()
            .into_parts()
            .0
    };
    let mut parts = request(&setup.cloudflare.token("mom@family.com").unwrap());
    setup
        .authenticator
        .authenticate_request(&mut parts, &setup.state.access)
        .await
        .unwrap();
    let user = parts.extensions.get::<AuthenticatedUser>().unwrap();
    assert_eq!(user.user_id.as_str(), "mom");

    let mut parts = request("garbage");
    let result = setup
        .authenticator
        .authenticate_request(&mut parts, &setup.state.access)
        .await;
    assert!(result.is_err());
    assert!(parts.extensions.get::<AuthenticatedUser>().is_none());
}

#[tokio::test]
async fn unknown_and_disabled_users_get_403() {
    let setup = setup();
    for (email, expected) in [
        ("stranger@family.com", "UnknownUser"),
        ("grandpa@family.com", "DisabledUser"),
    ] {
        for (header, issuer) in [(CLOUDFLARE, &setup.cloudflare), (PROXY, &setup.pocket_id)] {
            let error = setup
                .send(&[(header, &issuer.token(email).unwrap())])
                .await
                .unwrap_err();
            assert_eq!(error.status(), StatusCode::FORBIDDEN);
            assert_eq!(format!("{error:?}"), expected);
        }
    }
}

#[tokio::test]
async fn unacceptable_claims_get_401() {
    let setup = setup();
    for (header, issuer) in [(CLOUDFLARE, &setup.cloudflare), (PROXY, &setup.pocket_id)] {
        let good = issuer.claims("stefan@family.com");
        let now = good["iat"].as_u64().unwrap();

        let expired = issuer
            .sign(&with(good.clone(), "exp", json!(now - 120)))
            .unwrap();
        let error = setup.send(&[(header, &expired)]).await.unwrap_err();
        assert!(matches!(error, AuthError::ExpiredToken), "{error}");
        assert_eq!(error.status(), StatusCode::UNAUTHORIZED);

        for bad in [
            with(good.clone(), "nbf", json!(now + 120)),
            with(good.clone(), "aud", json!(["another-app"])),
            with(good.clone(), "aud", json!("another-app")),
            with(good.clone(), "iss", json!("https://evil.example.com")),
            with(good.clone(), "email", json!("")),
            without(good.clone(), "exp"),
            without(good.clone(), "aud"),
            without(good.clone(), "iss"),
            without(good.clone(), "email"),
        ] {
            let result = setup.send(&[(header, &issuer.sign(&bad).unwrap())]).await;
            Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
        }
    }
}

#[tokio::test]
async fn forged_tokens_get_401() {
    let setup = setup();
    let token = setup.cloudflare.token("mom@family.com").unwrap();
    let [header, _, signature] = token.split('.').collect::<Vec<_>>()[..] else {
        panic!("a JWT has three parts")
    };

    // mom's signature on stefan's claims
    let admin = setup.cloudflare.token("stefan@family.com").unwrap();
    let admin_claims = admin.split('.').nth(1).unwrap();
    let swapped = format!("{header}.{admin_claims}.{signature}");
    // one changed character in the signature
    let mut damaged = token.clone().into_bytes();
    let middle = damaged.len() - signature.len() / 2;
    damaged[middle] = if damaged[middle] == b'A' { b'B' } else { b'A' };
    let damaged = String::from_utf8(damaged).unwrap();
    // right claims and key ID, attacker's key
    let attacker = EphemeralIssuer::generate(config(&setup.state).cloudflare).unwrap();
    let foreign_key = attacker.token("stefan@family.com").unwrap();
    let unknown_kid = attacker
        .with_kid("other")
        .token("stefan@family.com")
        .unwrap();
    // the public key used as an HMAC secret
    let jwks = serde_json::to_string(&setup.cloudflare.jwks().unwrap()).unwrap();
    let mut hs256 = Header::new(Algorithm::HS256);
    hs256.kid = Some("ephemeral".into());
    let confused = encode(
        &hs256,
        &setup.cloudflare.claims("stefan@family.com"),
        &EncodingKey::from_secret(jwks.as_bytes()).unwrap(),
    )
    .unwrap();
    let unsigned = format!("{header}.{admin_claims}.");

    for forged in [
        &swapped,
        &damaged,
        &foreign_key,
        &unknown_kid,
        &confused,
        &unsigned,
        "",
        "a.b.c",
    ] {
        let result = setup.send(&[(CLOUDFLARE, forged)]).await;
        Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn tokens_only_work_for_their_own_issuer() {
    let setup = setup();
    let cloudflare = setup.cloudflare.token("stefan@family.com").unwrap();
    let pocket_id = setup.pocket_id.token("stefan@family.com").unwrap();
    for headers in [
        vec![(CLOUDFLARE, pocket_id.as_str())],
        vec![(PROXY, cloudflare.as_str())],
        // A bad Cloudflare token is not rescued by a good Pocket ID token.
        vec![(CLOUDFLARE, "bad"), (PROXY, pocket_id.as_str())],
    ] {
        let result = setup.send(&headers).await;
        Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
    }
    // Plain identity headers mean nothing.
    for headers in [
        vec![],
        vec![("cf-access-authenticated-user-email", "stefan@family.com")],
        vec![("x-auth-request-email", "stefan@family.com")],
        vec![("authorization", "Basic c3RlZmFuOng=")],
    ] {
        let error = setup.send(&headers).await.unwrap_err();
        assert!(matches!(error, AuthError::MissingToken), "{error}");
    }
}

#[tokio::test]
async fn id_token_is_used_when_the_access_token_has_no_email() {
    let setup = setup();
    let claims = without(setup.pocket_id.claims("mom@family.com"), "email");
    let access_token = setup.pocket_id.sign(&claims).unwrap();
    let id_token = format!(
        "Bearer {}",
        setup.pocket_id.token("mom@family.com").unwrap()
    );
    let headers = [(PROXY, access_token.as_str()), ("authorization", &id_token)];
    let user = setup.send(&headers).await.unwrap();
    assert_eq!(user.user_id.as_str(), "mom");

    let result = setup
        .send(&[(PROXY, "bad"), ("authorization", &id_token)])
        .await;
    Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn es256_tokens_get_the_same_checks() {
    let state = fixtures();
    let config = config(&state);
    let pocket_id = EphemeralIssuer::generate_es256(config.pocket_id.clone()).unwrap();
    let cloudflare = EphemeralIssuer::generate(config.cloudflare.clone()).unwrap();
    let setup = Setup {
        authenticator: Authenticator::with_sources(
            &config,
            cloudflare.source().unwrap(),
            pocket_id.source().unwrap(),
        ),
        cloudflare,
        pocket_id,
        state,
    };
    let bearer = |token: String| format!("Bearer {token}");
    let good = setup.pocket_id.claims("mom@family.com");
    let now = good["iat"].as_u64().unwrap();

    let token = bearer(setup.pocket_id.sign(&good).unwrap());
    let user = setup.send(&[("authorization", &token)]).await.unwrap();
    assert_eq!(user.user_id.as_str(), "mom");

    for bad in [
        with(good.clone(), "exp", json!(now - 120)),
        with(good.clone(), "nbf", json!(now + 120)),
        with(good.clone(), "aud", json!("another-app")),
        with(good.clone(), "iss", json!("https://evil.example.com")),
    ] {
        let token = bearer(setup.pocket_id.sign(&bad).unwrap());
        let result = setup.send(&[("authorization", &token)]).await;
        Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
    }

    // Same key ID and claims, but signed by other keys: one of the same kind,
    // and an RSA key whose header claims RS256.
    for other in [
        EphemeralIssuer::generate_es256(config.pocket_id.clone()).unwrap(),
        EphemeralIssuer::generate(config.pocket_id.clone()).unwrap(),
    ] {
        let token = bearer(other.sign(&good).unwrap());
        let result = setup.send(&[("authorization", &token)]).await;
        Setup::assert_rejected(result, StatusCode::UNAUTHORIZED);
    }
}
