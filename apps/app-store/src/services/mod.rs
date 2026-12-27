//! What the handlers talk to, built from the environment.

mod deployments;

use std::sync::Arc;

use homelab_adapters::{
    DeployAdapter, HttpPresenceClient, MockDeployAdapter, PackageCatalogAdapter, PresenceAdapter,
    StaticPackageCatalog,
    config::{CatalogSelector, DeploySelector, SelectorError},
};
use homelab_auth::{AuthConfig, Authenticator};
use homelab_state_core::{AppInfo, StateRepo, StateRepoConfig};
use laravel::container::{Container, Registrar};

pub use deployments::{DeployStatus, DeployUpdated, Deployments, start_deploy};

use crate::config::Homelab;

pub fn register(app: &mut Registrar) {
    app.singleton(async |app| {
        let env = app.config().section::<Homelab>();
        let info = AppInfo {
            name: "app-store".into(),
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
        let client = HttpPresenceClient::from_lookup(|name| env.lookup(name))?;
        let client: Arc<dyn PresenceAdapter> = Arc::new(client);
        Ok(client)
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        match CatalogSelector::from_lookup(|name| env.lookup(name))? {
            CatalogSelector::Static => {
                let adapter: Arc<dyn PackageCatalogAdapter> = Arc::new(StaticPackageCatalog);
                Ok(adapter)
            }
            CatalogSelector::Nixpkgs => Err(SelectorError::Unavailable {
                variable: CatalogSelector::VARIABLE,
                value: "nixpkgs",
                instead: "static",
            }
            .into()),
        }
    });
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        match DeploySelector::from_lookup(|name| env.lookup(name))? {
            DeploySelector::Mock => {
                let adapter: Arc<dyn DeployAdapter> = Arc::new(MockDeployAdapter::default());
                Ok(adapter)
            }
            DeploySelector::Nixos => Err(SelectorError::Unavailable {
                variable: DeploySelector::VARIABLE,
                value: "nixos",
                instead: "mock",
            }
            .into()),
        }
    });
    // Built at the first request that needs it.
    app.singleton(async |app| Ok(Deployments::new(app.resolve::<dyn DeployAdapter>().await?)));
}

/// Builds every service, so that a missing or wrong variable stops the start
/// instead of failing the first request.
///
/// # Errors
///
/// If a service cannot be built.
pub async fn check(app: &Container) -> laravel::Result<()> {
    app.resolve::<Authenticator>().await?;
    app.resolve::<dyn DeployAdapter>().await?;
    app.resolve::<dyn PackageCatalogAdapter>().await?;
    app.resolve::<dyn PresenceAdapter>().await?;
    Ok(())
}
