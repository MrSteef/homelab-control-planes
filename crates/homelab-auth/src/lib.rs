//! Turns a request's signed token into an [`AuthenticatedUser`].
//!
//! Two issuers are trusted: Cloudflare Access for requests from the internet,
//! and Pocket ID (through `oauth2-proxy`/Caddy) on the LAN. Every request goes
//! through the same cryptographic verification. There is no way to turn it
//! off; tests mint real tokens with `testing::EphemeralIssuer`.

mod authenticator;
mod jwks;
#[cfg(feature = "test-support")]
pub mod testing;
mod user;
mod verifier;

pub use authenticator::{AuthConfig, Authenticator, ConfigError};
pub use jwks::{HttpJwksSource, InMemoryJwksSource, JwksError, JwksSource};
pub use user::{AuthenticatedUser, resolve_user};
pub use verifier::{AuthError, IssuerConfig, JwtVerifier};

pub use jsonwebtoken::jwk::JwkSet;
