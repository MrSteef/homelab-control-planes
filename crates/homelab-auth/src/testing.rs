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
    rsa::{KeyPair, KeySize},
};
use jsonwebtoken::{
    Algorithm, EncodingKey, Header, encode,
    jwk::{Jwk, JwkSet},
};
use serde_json::{Value, json};

use crate::{InMemoryJwksSource, IssuerConfig, JwtVerifier};

pub struct EphemeralIssuer {
    config: IssuerConfig,
    kid: String,
    key: EncodingKey,
}

impl EphemeralIssuer {
    /// Generates a new RSA-2048 key pair.
    ///
    /// # Panics
    ///
    /// If the system cannot generate keys.
    pub fn generate(config: IssuerConfig) -> Self {
        let pair = KeyPair::generate(KeySize::Rsa2048).expect("RSA key generation");
        let der: Pkcs8V1Der<'_> = pair.as_der().expect("PKCS#8 encoding");
        let pem = pem::encode(&pem::Pem::new("PRIVATE KEY", der.as_ref()));
        Self {
            config,
            kid: "ephemeral".into(),
            key: EncodingKey::from_rsa_pem(pem.as_bytes()).expect("a valid RSA key"),
        }
    }

    pub fn with_kid(mut self, kid: impl Into<String>) -> Self {
        self.kid = kid.into();
        self
    }

    /// The public half, as an issuer would publish it.
    pub fn jwks(&self) -> JwkSet {
        let mut jwk = Jwk::from_encoding_key(&self.key, Algorithm::RS256).expect("a public key");
        jwk.common.key_id = Some(self.kid.clone());
        JwkSet { keys: vec![jwk] }
    }

    pub fn source(&self) -> Arc<InMemoryJwksSource> {
        Arc::new(InMemoryJwksSource::new(self.jwks()))
    }

    pub fn verifier(&self) -> JwtVerifier {
        JwtVerifier::new(&self.config, self.source())
    }

    /// Claims of a token that is valid for the next five minutes.
    pub fn claims(&self, email: &str) -> Value {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("a clock after 1970")
            .as_secs();
        json!({
            "iss": self.config.issuer,
            "aud": [self.config.audience],
            "sub": email,
            "email": email,
            "iat": now,
            "nbf": now,
            "exp": now + 300,
        })
    }

    /// A valid token for `email`.
    pub fn token(&self, email: &str) -> String {
        self.sign(&self.claims(email))
    }

    /// Signs arbitrary claims, for expired or otherwise unacceptable tokens.
    pub fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(self.kid.clone());
        encode(&header, claims, &self.key).expect("signing")
    }
}
