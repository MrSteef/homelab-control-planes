//! The device menu in the header.

use homelab_adapters::{FleetHealthAdapter, PresenceAdapter};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::http::Current;

/// Always the caller's own devices, for admins as well.
pub async fn show(
    current: Current,
    presence: Inject<dyn PresenceAdapter>,
    health: Inject<dyn FleetHealthAdapter>,
) -> laravel::Result<Json<Value>> {
    let devices = match presence.user_devices(&current.user.user_id).await {
        Ok(found) => Some(found.devices),
        Err(error) => {
            tracing::warn!("cannot list devices: {error}");
            None
        }
    };
    let maintenance = &current.state().system.maintenance;
    let deployed = health.health(maintenance).await.ok();
    Ok(Json(json!({
        // `null` if the presence service cannot be reached.
        "devices": devices,
        "deployed_commit_sha": deployed.and_then(|health| health.deployment.deployed_commit_sha),
    })))
}
