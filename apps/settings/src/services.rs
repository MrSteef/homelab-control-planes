//! What the handlers talk to, built from the environment.

use std::sync::Arc;

use homelab_adapters::{
    DevSecretsAdapter, FleetHealthAdapter, MockFleetHealthAdapter, SecretsAdapter,
    config::{HealthSelector, SecretsSelector, SelectorError},
    secrets::DEV_SECRETS_FILE,
};
use homelab_state_core::StateRepo;
use homelab_web::Homelab;
use laravel::container::{Container, Registrar};

pub fn register(app: &mut Registrar) {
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
}

/// Builds every service, so that a missing or wrong variable stops the start
/// instead of failing the first request.
///
/// # Errors
///
/// If a service cannot be built.
pub async fn check(app: &Container) -> laravel::Result<()> {
    app.resolve::<dyn FleetHealthAdapter>().await?;
    app.resolve::<dyn SecretsAdapter>().await?;
    Ok(())
}
