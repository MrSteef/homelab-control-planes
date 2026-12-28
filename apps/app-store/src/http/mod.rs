pub mod handlers;
pub mod middleware;

use homelab_state_core::Mutation;
use laravel::prelude::*;

use crate::services::start_deploy;

/// Rolls the change out and goes back to the page with a message about it.
pub async fn saved<T: Sync>(mutation: &Mutation<T>, message: &str) -> laravel::Result<Redirect> {
    if let Some(commit) = &mutation.commit {
        let devices = mutation.snapshot.state.system.devices.keys();
        start_deploy(commit.clone(), devices.cloned().collect()).await?;
    }
    homelab_web::saved(mutation, message)
}
