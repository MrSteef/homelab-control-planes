//! Everything outside the state repository that a control plane talks to.
//!
//! Each external system sits behind an async trait, chosen by an `ADAPTER_*`
//! environment variable (see [`config`]). The live NixOS implementations follow
//! once `homelab-core` exists; the others are here.

pub mod catalog;
pub mod cloudflare;
pub mod config;
pub mod deploy;
pub mod health;
pub mod presence;
pub mod progress;
pub mod projects;
pub mod secrets;

pub use catalog::{PackageCatalogAdapter, StaticPackageCatalog};
pub use cloudflare::{CloudflareAdapter, DryRunCloudflareAdapter, LiveCloudflareAdapter};
pub use deploy::{DeployAdapter, MockDeployAdapter};
pub use health::{FleetHealthAdapter, MockFleetHealthAdapter};
pub use presence::{HttpPresenceClient, PresenceAdapter};
pub use projects::{MockProjectProvisioner, ProjectProvisionerAdapter};
pub use secrets::{DevSecretsAdapter, SecretsAdapter};

#[derive(Debug, thiserror::Error)]
pub enum AdapterError {
    #[error("{0} was not found")]
    NotFound(String),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    /// The external system refused or could not be reached.
    #[error("{system}: {message}")]
    External {
        system: &'static str,
        message: String,
    },
}

/// `count` days in seconds.
fn days(count: u32) -> i64 {
    i64::from(count).saturating_mul(24 * 60 * 60)
}

/// Current time in Unix seconds.
fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs().cast_signed())
}
