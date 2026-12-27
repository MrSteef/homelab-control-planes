//! Test harness: an issuer with a throwaway RSA key that mints real tokens.
//!
//! Only compiled with the `test-support` feature, which must be enabled from
//! `[dev-dependencies]` alone. It exercises the production verifier unchanged.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    encoding::{AsDer, Pkcs8V1Der},
    rand::SystemRandom,
    rsa::{KeyPair, KeySize},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use jsonwebtoken::{
    Algorithm, EncodingKey, Header, encode,
    jwk::{Jwk, JwkSet},
};
use serde_json::{Value, json};

use crate::{InMemoryJwksSource, IssuerConfig, JwtVerifier};

/// The harness itself failed; tests can simply unwrap this.
#[derive(Debug, thiserror::Error)]
pub enum TestingError {
    #[error("cannot generate a key")]
    KeyGeneration,
    #[error("cannot encode the key or sign the token: {0}")]
    Jwt(#[from] jsonwebtoken::errors::Error),
}

pub struct EphemeralIssuer {
    config: IssuerConfig,
    kid: String,
    key: EncodingKey,
    algorithm: Algorithm,
}

impl EphemeralIssuer {
    /// Generates a new RSA-2048 key pair.
    ///
    /// # Errors
    ///
    /// If the system cannot generate keys.
    pub fn generate(config: IssuerConfig) -> Result<Self, TestingError> {
        let pair = KeyPair::generate(KeySize::Rsa2048).map_err(|_| TestingError::KeyGeneration)?;
        let der: Pkcs8V1Der<'_> = pair.as_der().map_err(|_| TestingError::KeyGeneration)?;
        let pem = pem::encode(&pem::Pem::new("PRIVATE KEY", der.as_ref()));
        Ok(Self {
            config,
            kid: "ephemeral".into(),
            key: EncodingKey::from_rsa_pem(pem.as_bytes())?,
            algorithm: Algorithm::RS256,
        })
    }

    /// Generates a new P-256 key pair, for an issuer that signs with ES256.
    ///
    /// # Errors
    ///
    /// If the system cannot generate keys.
    pub fn generate_es256(config: IssuerConfig) -> Result<Self, TestingError> {
        let pkcs8 =
            EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &SystemRandom::new())
                .map_err(|_| TestingError::KeyGeneration)?;
        let pem = pem::encode(&pem::Pem::new("PRIVATE KEY", pkcs8.as_ref()));
        Ok(Self {
            config,
            kid: "ephemeral".into(),
            key: EncodingKey::from_ec_pem(pem.as_bytes())?,
            algorithm: Algorithm::ES256,
        })
    }

    #[must_use]
    pub fn with_kid(mut self, kid: impl Into<String>) -> Self {
        self.kid = kid.into();
        self
    }

    /// The public half, as an issuer would publish it.
    ///
    /// # Errors
    ///
    /// If the public key cannot be derived.
    pub fn jwks(&self) -> Result<JwkSet, TestingError> {
        let mut jwk = Jwk::from_encoding_key(&self.key, self.algorithm)?;
        jwk.common.key_id = Some(self.kid.clone());
        Ok(JwkSet { keys: vec![jwk] })
    }

    /// # Errors
    ///
    /// See [`EphemeralIssuer::jwks`].
    pub fn source(&self) -> Result<Arc<InMemoryJwksSource>, TestingError> {
        Ok(Arc::new(InMemoryJwksSource::new(self.jwks()?)))
    }

    /// # Errors
    ///
    /// See [`EphemeralIssuer::jwks`].
    pub fn verifier(&self) -> Result<JwtVerifier, TestingError> {
        Ok(JwtVerifier::new(&self.config, self.source()?))
    }

    /// Claims of a token that is valid for the next five minutes.
    #[must_use]
    pub fn claims(&self, email: &str) -> Value {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        json!({
            "iss": self.config.issuer,
            "aud": [self.config.audience],
            "sub": email,
            "email": email,
            "iat": now,
            "nbf": now,
            "exp": now.saturating_add(300),
        })
    }

    /// A valid token for `email`.
    ///
    /// # Errors
    ///
    /// If signing fails.
    pub fn token(&self, email: &str) -> Result<String, TestingError> {
        self.sign(&self.claims(email))
    }

    /// Signs arbitrary claims, for expired or otherwise unacceptable tokens.
    ///
    /// # Errors
    ///
    /// If signing fails.
    pub fn sign(&self, claims: &Value) -> Result<String, TestingError> {
        let mut header = Header::new(self.algorithm);
        header.kid = Some(self.kid.clone());
        Ok(encode(&header, claims, &self.key)?)
    }
}
