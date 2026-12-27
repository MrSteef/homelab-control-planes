//! What the handlers talk to, built from the environment.

mod jobs;

use std::sync::Arc;

use homelab_adapters::{
    MockProjectProvisioner, ProjectProvisionerAdapter,
    config::{ProjectsSelector, SelectorError},
};
use homelab_state_core::StateRepo;
use homelab_web::Homelab;
use laravel::container::{Container, Registrar};

pub use jobs::{Job, JobKind, JobsStatus, ProjectJobs, Work, start};

pub fn register(app: &mut Registrar) {
    app.singleton_as(async |app| {
        let env = app.config().section::<Homelab>();
        match ProjectsSelector::from_lookup(|name| env.lookup(name))? {
            ProjectsSelector::Mock => {
                let adapter: Arc<dyn ProjectProvisionerAdapter> =
                    Arc::new(MockProjectProvisioner::default());
                Ok(adapter)
            }
            ProjectsSelector::Nixos => Err(SelectorError::Unavailable {
                variable: ProjectsSelector::VARIABLE,
                value: "nixos",
                instead: "mock",
            }
            .into()),
        }
    });
    // Built at the first request that needs it.
    app.singleton(async |app| {
        Ok(ProjectJobs::new(
            app.resolve::<dyn ProjectProvisionerAdapter>().await?,
            app.resolve::<StateRepo>().await?,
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
    app.resolve::<dyn ProjectProvisionerAdapter>().await?;
    Ok(())
}
