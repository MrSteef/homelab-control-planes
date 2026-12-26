use std::{env, sync::Arc};

use homelab_state_core::model::{AccessFile, SystemFile};
use http::{HeaderMap, header::AUTHORIZATION, request::Parts};

use crate::{
    AuthError, AuthenticatedUser, HttpJwksSource, IssuerConfig, JwksError, JwksSource, JwtVerifier,
    resolve_user,
};

const CLOUDFLARE_HEADER: &str = "Cf-Access-Jwt-Assertion";
const OAUTH2_PROXY_HEADER: &str = "X-Auth-Request-Access-Token";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} is not set")]
    Missing(&'static str),
    #[error("system.json has no identity service, so the OIDC issuer is unknown")]
    NoIdentityService,
    #[error(transparent)]
    Jwks(#[from] JwksError),
    #[cfg(debug_assertions)]
    #[error("DEV_TEST_JWKS_PATH: {0}")]
    DevKeys(String),
}

/// The two trusted issuers and where to find their keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthConfig {
    pub cloudflare: IssuerConfig,
    pub cloudflare_jwks_url: String,
    pub pocket_id: IssuerConfig,
    pub pocket_id_jwks_url: String,
}

impl AuthConfig {
    /// Issuers come from `system.json`, audiences from `CF_ACCESS_AUD` and
    /// `OIDC_CLIENT_ID`.
    ///
    /// # Errors
    ///
    /// If an audience variable is missing, or the identity service is.
    pub fn from_env(system: &SystemFile) -> Result<Self, ConfigError> {
        Self::from_lookup(system, |name| env::var(name).ok())
    }

    /// # Errors
    ///
    /// If an audience variable is missing, or the identity service is.
    pub fn from_lookup(
        system: &SystemFile,
        lookup: impl Fn(&str) -> Option<String>,
    ) -> Result<Self, ConfigError> {
        let required = |name: &'static str| {
            lookup(name)
                .filter(|value| !value.trim().is_empty())
                .ok_or(ConfigError::Missing(name))
        };
        let team = format!("https://{}", system.auth.cloudflare_team_domain);
        let pocket_id = system.oidc_issuer().ok_or(ConfigError::NoIdentityService)?;
        Ok(Self {
            cloudflare_jwks_url: format!("{team}/cdn-cgi/access/certs"),
            cloudflare: IssuerConfig {
                issuer: team,
                audience: required("CF_ACCESS_AUD")?,
            },
            pocket_id_jwks_url: format!("{pocket_id}/.well-known/jwks.json"),
            pocket_id: IssuerConfig {
                issuer: pocket_id,
                audience: required("OIDC_CLIENT_ID")?,
            },
        })
    }
}

/// Authenticates requests from either issuer.
pub struct Authenticator {
    cloudflare: JwtVerifier,
    pocket_id: JwtVerifier,
}

impl Authenticator {
    #[must_use]
    pub const fn new(cloudflare: JwtVerifier, pocket_id: JwtVerifier) -> Self {
        Self {
            cloudflare,
            pocket_id,
        }
    }

    /// Fetches keys from the configured issuers.
    ///
    /// In debug builds only, `DEV_TEST_JWKS_PATH` may name a local JWKS file to
    /// take the public keys from instead, for UI work without a network. Tokens
    /// are verified in exactly the same way.
    ///
    /// # Errors
    ///
    /// If no HTTP client can be created, or the development key file is unusable.
    pub fn from_config(config: &AuthConfig) -> Result<Self, ConfigError> {
        #[cfg(debug_assertions)]
        if let Some(path) = env::var_os("DEV_TEST_JWKS_PATH") {
            let keys = dev_keys(std::path::Path::new(&path))?;
            return Ok(Self::with_sources(config, Arc::clone(&keys), keys));
        }
        Ok(Self::with_sources(
            config,
            Arc::new(HttpJwksSource::new(&config.cloudflare_jwks_url)?),
            Arc::new(HttpJwksSource::new(&config.pocket_id_jwks_url)?),
        ))
    }

    pub fn with_sources(
        config: &AuthConfig,
        cloudflare_keys: Arc<dyn JwksSource>,
        pocket_id_keys: Arc<dyn JwksSource>,
    ) -> Self {
        Self::new(
            JwtVerifier::new(&config.cloudflare, cloudflare_keys),
            JwtVerifier::new(&config.pocket_id, pocket_id_keys),
        )
    }

    /// Verifies the request's token and resolves its user in `access`.
    ///
    /// # Errors
    ///
    /// See [`AuthError`]; [`AuthError::status`] gives the HTTP status to answer.
    pub async fn authenticate(
        &self,
        headers: &HeaderMap,
        access: &AccessFile,
    ) -> Result<AuthenticatedUser, AuthError> {
        resolve_user(&self.verified_email(headers).await?, access)
    }

    /// Like [`Authenticator::authenticate`], and stores the user in the request
    /// extensions for handlers.
    ///
    /// # Errors
    ///
    /// See [`Authenticator::authenticate`]. No user is stored in that case.
    pub async fn authenticate_request(
        &self,
        request: &mut Parts,
        access: &AccessFile,
    ) -> Result<(), AuthError> {
        request.extensions.remove::<AuthenticatedUser>();
        let user = self.authenticate(&request.headers, access).await?;
        request.extensions.insert(user);
        Ok(())
    }

    async fn verified_email(&self, headers: &HeaderMap) -> Result<String, AuthError> {
        // A request that came through Cloudflare is judged on that token alone:
        // if it is bad, no other header can make up for it.
        if let Some(token) = headers.get(CLOUDFLARE_HEADER) {
            return self.cloudflare.verify(token_text(token)?).await;
        }

        // oauth2-proxy can send the access token and the ID token side by side.
        // Access tokens need not carry an email, so fall through to the other
        // token in exactly that case.
        let mut result = match headers.get(OAUTH2_PROXY_HEADER) {
            Some(token) => self.pocket_id.verify(token_text(token)?).await,
            None => Err(AuthError::MissingToken),
        };
        if matches!(
            result,
            Err(AuthError::MissingToken | AuthError::MissingEmail)
        ) && let Some(header) = headers.get(AUTHORIZATION)
            && let Some(token) = bearer(token_text(header)?)
        {
            result = self.pocket_id.verify(token).await;
        }
        result
    }
}

fn token_text(value: &http::HeaderValue) -> Result<&str, AuthError> {
    value
        .to_str()
        .map_err(|_| AuthError::InvalidToken("not ASCII".into()))
}

fn bearer(header: &str) -> Option<&str> {
    let (scheme, token) = header.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| !token.is_empty())
}

#[cfg(debug_assertions)]
fn dev_keys(path: &std::path::Path) -> Result<Arc<dyn JwksSource>, ConfigError> {
    let json = std::fs::read_to_string(path).map_err(|e| ConfigError::DevKeys(e.to_string()))?;
    let keys = serde_json::from_str(&json).map_err(|e| ConfigError::DevKeys(e.to_string()))?;
    tracing::warn!(path = %path.display(), "trusting local development signing keys");
    Ok(Arc::new(crate::InMemoryJwksSource::new(keys)))
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dev_keys_are_read_from_a_jwks_file() {
        let issuer = crate::testing::EphemeralIssuer::generate(IssuerConfig {
            issuer: "https://id.family.com".into(),
            audience: "settings".into(),
        })
        .unwrap();
        let path = env::temp_dir().join(format!("homelab-jwks-{}.json", std::process::id()));
        std::fs::write(
            &path,
            serde_json::to_string(&issuer.jwks().unwrap()).unwrap(),
        )
        .unwrap();
        let loaded = dev_keys(&path);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(
            *loaded.unwrap().keys().await.unwrap(),
            issuer.jwks().unwrap()
        );
        assert!(dev_keys(&path).is_err());
    }
}
