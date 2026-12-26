use std::sync::Arc;

use http::StatusCode;
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    errors::ErrorKind,
    jwk::{Jwk, JwkSet, PublicKeyUse},
};
use serde::Deserialize;

use crate::{JwksError, JwksSource};

/// Tolerated clock difference with the issuer.
const LEEWAY_SECONDS: u64 = 30;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("no access token in the request")]
    MissingToken,
    #[error("the access token has expired")]
    ExpiredToken,
    #[error("the access token is invalid: {0}")]
    InvalidToken(String),
    #[error("the access token has no email claim")]
    MissingEmail,
    /// The issuer's keys could not be fetched and none are cached.
    #[error("cannot verify tokens right now: {0}")]
    KeysUnavailable(#[from] JwksError),
    #[error("this account has no access")]
    UnknownUser,
    #[error("this account is disabled")]
    DisabledUser,
    #[error("only an admin may do this")]
    AdminRequired,
}

impl AuthError {
    #[must_use]
    pub const fn status(&self) -> StatusCode {
        match self {
            Self::MissingToken
            | Self::ExpiredToken
            | Self::InvalidToken(_)
            | Self::MissingEmail => StatusCode::UNAUTHORIZED,
            Self::UnknownUser | Self::DisabledUser | Self::AdminRequired => StatusCode::FORBIDDEN,
            Self::KeysUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
        }
    }
}

/// What a token must claim to be accepted from one issuer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuerConfig {
    pub issuer: String,
    pub audience: String,
}

/// Verifies RS256 tokens of a single issuer.
pub struct JwtVerifier {
    keys: Arc<dyn JwksSource>,
    validation: Validation,
}

#[derive(Deserialize)]
struct Claims {
    email: Option<String>,
}

impl JwtVerifier {
    pub fn new(config: &IssuerConfig, keys: Arc<dyn JwksSource>) -> Self {
        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&[&config.issuer]);
        validation.set_audience(&[&config.audience]);
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        validation.validate_nbf = true;
        validation.leeway = LEEWAY_SECONDS;
        Self { keys, validation }
    }

    /// Checks signature, `iss`, `aud`, `exp` and `nbf`, and returns the
    /// lowercased `email` claim.
    ///
    /// # Errors
    ///
    /// If any check fails, the email is missing, or no keys can be loaded.
    pub async fn verify(&self, token: &str) -> Result<String, AuthError> {
        let header = decode_header(token).map_err(|e| rejected(&e))?;
        let kid = header
            .kid
            .ok_or_else(|| AuthError::InvalidToken("no key ID".into()))?;
        let key = self.decoding_key(&kid).await?;
        let claims = decode::<Claims>(token, &key, &self.validation)
            .map_err(|e| rejected(&e))?
            .claims;
        claims
            .email
            .map(|email| email.trim().to_lowercase())
            .filter(|email| !email.is_empty())
            .ok_or(AuthError::MissingEmail)
    }

    async fn decoding_key(&self, kid: &str) -> Result<DecodingKey, AuthError> {
        let keys = self.keys.keys().await?;
        if let Some(jwk) = signing_key(&keys, kid) {
            return DecodingKey::from_jwk(jwk).map_err(|e| rejected(&e));
        }
        // Probably a key rotation. If the refresh fails, the token is still
        // simply signed by a key we do not know.
        if let Ok(keys) = self.keys.refresh().await
            && let Some(jwk) = signing_key(&keys, kid)
        {
            return DecodingKey::from_jwk(jwk).map_err(|e| rejected(&e));
        }
        Err(AuthError::InvalidToken("unknown signing key".into()))
    }
}

fn signing_key<'a>(keys: &'a JwkSet, kid: &str) -> Option<&'a Jwk> {
    keys.find(kid)
        .filter(|jwk| !matches!(jwk.common.public_key_use, Some(PublicKeyUse::Encryption)))
}

fn rejected(error: &jsonwebtoken::errors::Error) -> AuthError {
    match error.kind() {
        ErrorKind::ExpiredSignature => AuthError::ExpiredToken,
        _ => AuthError::InvalidToken(error.to_string()),
    }
}
