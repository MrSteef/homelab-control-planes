//! What the handlers talk to, built from the environment.

mod deployments;

use std::sync::Arc;

use homelab_adapters::{
    DeployAdapter, MockDeployAdapter, PackageCatalogAdapter, StaticPackageCatalog,
    config::{CatalogSelector, DeploySelector, SelectorError},
};
use homelab_web::Homelab;
use laravel::container::{Container, Registrar};

pub use deployments::{DeployStatus, Deployments, start_deploy};

pub fn register(app: &mut Registrar) {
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
    app.resolve::<dyn DeployAdapter>().await?;
    app.resolve::<dyn PackageCatalogAdapter>().await?;
    Ok(())
}
