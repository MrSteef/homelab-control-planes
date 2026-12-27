//! The device menu in the header.

use std::collections::BTreeMap;

use homelab_adapters::{PresenceAdapter, deploy::DeviceSyncStatus};
use homelab_web::Current;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::services::Deployments;

/// Always the caller's own devices, for admins as well.
pub async fn show(
    current: Current,
    presence: Inject<dyn PresenceAdapter>,
    deployments: Inject<Deployments>,
) -> laravel::Result<Json<Value>> {
    let devices = match presence.user_devices(&current.user.user_id).await {
        Ok(found) => found.devices,
        Err(error) => {
            tracing::warn!("cannot list devices: {error}");
            // The presence service cannot be reached.
            return Ok(Json(json!({ "devices": null })));
        }
    };
    let ids: Vec<_> = devices.iter().map(|d| d.device_id.clone()).collect();
    let states = deployments.adapter.device_states(&ids).await;
    let states: BTreeMap<_, _> = states
        .inspect_err(|error| tracing::warn!("cannot ask for the state of devices: {error}"))
        .unwrap_or_default()
        .into_iter()
        .map(|state| (state.device_id.clone(), state))
        .collect();
    let devices: Vec<_> = devices
        .iter()
        .map(|device| {
            let state = states.get(&device.device_id);
            json!({
                "id": device.device_id,
                "display_name": device.display_name,
                "last_seen_at": device.last_seen_at,
                "status": state.map_or(DeviceSyncStatus::Unknown, |state| state.status),
                // What it was told to run, or else what it said itself.
                "commit_sha": state
                    .and_then(|state| state.synced_commit_sha.as_ref())
                    .or(device.device_commit_sha.as_ref()),
            })
        })
        .collect();
    Ok(Json(json!({ "devices": devices })))
}
