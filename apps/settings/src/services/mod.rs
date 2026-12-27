//! What the handlers talk to, built from the environment.

mod cloudflare_sync;

use std::sync::Arc;

use homelab_adapters::{
    CloudflareAdapter, DevSecretsAdapter, FleetHealthAdapter, HttpPresenceClient,
    MockFleetHealthAdapter, PresenceAdapter, SecretsAdapter, cloudflare,
    config::{CloudflareSelector, HealthSelector, SecretsSelector, SelectorError},
    secrets::DEV_SECRETS_FILE,
};
use homelab_auth::{AuthConfig, Authenticator};
use homelab_state_core::{AppInfo, StateRepo, StateRepoConfig};
use laravel::container::{Container, Registrar};

pub use cloudflare_sync::{CloudflareSync, SyncResult, SyncStatus, start_sync};

use crate::config::Homelab;

pub fn register(app: &mut Registrar) {
    app.singleton(async |app| {
        let env = app.config().section::<Homelab>();
        let info = AppInfo {
            name: "settings".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        };
        let config = StateRepoConfig::from_lookup(info, |name| env.lookup(name))?;
        Ok(StateRepo::open(config).await?)
    });
    // The issuers are read once. Changing the identity domain or the
    // Cloudflare team needs a restart.
    app.singleton(async |app| {
        let system = app
            .resolve::<StateRepo>()
            .await?
            .read_snapshot()
            .await?
            .state
            .system;
        let env = app.config().section::<Homelab>();
        let config = AuthConfig::from_lookup(&system, |name| env.lookup(name))?;
        Ok(Authenticator::from_config(&config)?)
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        Ok(cloudflare::from_lookup(|name| env.lookup(name))?)
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        let client = HttpPresenceClient::from_lookup(|name| env.lookup(name))?;
        let client: Arc<dyn PresenceAdapter> = Arc::new(client);
        Ok(client)
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        match HealthSelector::from_lookup(|name| env.lookup(name))? {
            HealthSelector::Mock => {
                let adapter: Arc<dyn FleetHealthAdapter> =
                    Arc::new(MockFleetHealthAdapter::default());
                Ok(adapter)
            }
            HealthSelector::Nixos => Err(SelectorError::Unavailable {
                variable: HealthSelector::VARIABLE,
                value: "nixos",
                instead: "mock",
            }
            .into()),
        }
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        match SecretsSelector::from_lookup(|name| env.lookup(name))? {
            SecretsSelector::Dev => {
                let repo = app.resolve::<StateRepo>().await?;
                let file = repo.path().join(DEV_SECRETS_FILE);
                let adapter: Arc<dyn SecretsAdapter> = Arc::new(DevSecretsAdapter::new(file));
                Ok(adapter)
            }
            SecretsSelector::Sops => Err(SelectorError::Unavailable {
                variable: SecretsSelector::VARIABLE,
                value: "sops",
                instead: "dev",
            }
            .into()),
        }
    });
    // Built at the first request that needs it.
    app.singleton(async |app| {
        let env = app.config().section::<Homelab>();
        let selected = CloudflareSelector::from_lookup(|name| env.lookup(name))?;
        Ok(CloudflareSync::new(
            app.resolve::<dyn CloudflareAdapter>().await?,
            app.resolve::<StateRepo>().await?,
            selected == CloudflareSelector::DryRun,
        ))
    });
}

/// Builds every service, so that a missing or wrong variable stops the start
/// instead of failing the first request.
///
/// # Errors
///
/// If a service cannot be built.
pub async fn check(app: &Container) -> laravel::Result<()> {
    app.resolve::<Authenticator>().await?;
    app.resolve::<dyn CloudflareAdapter>().await?;
    app.resolve::<dyn FleetHealthAdapter>().await?;
    app.resolve::<dyn PresenceAdapter>().await?;
    app.resolve::<dyn SecretsAdapter>().await?;
    Ok(())
}
