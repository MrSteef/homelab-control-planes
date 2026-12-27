//! Admin: `system.json`, hardware health and system secrets.

use std::collections::BTreeMap;

use homelab_adapters::{FleetHealthAdapter, SecretsAdapter, secrets::SecretPath};
use homelab_state_core::{
    EntityKey, HomelabState, StateError, StateRepo, TargetEntity,
    model::{AuthConfig, Device, DeviceRole, Domains, Id, Maintenance},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Deletion, NewPassword, name, parse_id};
use crate::{
    error::{self, invalid},
    http::{Body, Current, saved, saved_and_synced},
};

/// Offered in the form; admins can also type another key.
const KNOWN_SECRETS: [&str; 2] = ["cloudflare-api-token", "presence-api-secret"];

#[derive(Serialize)]
struct DeviceRow<'a> {
    id: &'a Id,
    etag: String,
    #[serde(flatten)]
    device: &'a Device,
}

pub async fn show(
    current: Current,
    health: Inject<dyn FleetHealthAdapter>,
    secrets: Inject<dyn SecretsAdapter>,
) -> laravel::Result<Page> {
    let system = &current.state().system;
    let devices = system
        .devices
        .iter()
        .map(|(id, device)| {
            Ok(DeviceRow {
                id,
                etag: current.etag(EntityKey::Device(id.clone()))?,
                device,
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    let mut known_secrets = BTreeMap::new();
    for key in KNOWN_SECRETS {
        let path = SecretPath::System {
            key: parse_id(key)?,
        };
        let exists = secrets.exists(&path).await.map_err(error::adapter)?;
        known_secrets.insert(key, exists);
    }
    let health = health.health(&system.maintenance).await;
    Ok(inertia::render(
        "admin/System",
        props! {
            domains => &system.domains,
            auth => &system.auth,
            maintenance => &system.maintenance,
            etags => json!({
                "domains": current.etag(EntityKey::SystemDomains)?,
                "auth": current.etag(EntityKey::SystemAuth)?,
                "maintenance": current.etag(EntityKey::SystemMaintenance)?,
            }),
            devices,
            secrets => known_secrets,
            health_error => health.as_ref().err().map(ToString::to_string),
            health => health.ok(),
        },
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section<T> {
    etag: String,
    value: T,
}

async fn update_section<T: Send + 'static>(
    current: &Current,
    repo: &StateRepo,
    entity: EntityKey,
    summary: &str,
    input: Section<T>,
    set: fn(&mut HomelabState, T),
) -> laravel::Result<Redirect> {
    let mutation = current
        .change(repo, entity, input.etag, summary, move |state, _| {
            set(state, input.value);
            Ok(())
        })
        .await?;
    saved_and_synced(&mutation, "System settings saved.").await
}

pub async fn update_domains(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<Section<Domains>>,
) -> laravel::Result<Redirect> {
    let entity = EntityKey::SystemDomains;
    let set = |state: &mut HomelabState, domains| state.system.domains = domains;
    update_section(&current, &repo, entity, "Edit domains", input, set).await
}

pub async fn update_auth(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<Section<AuthConfig>>,
) -> laravel::Result<Redirect> {
    let entity = EntityKey::SystemAuth;
    let set = |state: &mut HomelabState, auth| state.system.auth = auth;
    update_section(
        &current,
        &repo,
        entity,
        "Edit Cloudflare settings",
        input,
        set,
    )
    .await
}

pub async fn update_maintenance(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<Section<Maintenance>>,
) -> laravel::Result<Redirect> {
    let entity = EntityKey::SystemMaintenance;
    let set = |state: &mut HomelabState, value| state.system.maintenance = value;
    update_section(
        &current,
        &repo,
        entity,
        "Edit maintenance settings",
        input,
        set,
    )
    .await
}

/// There is always exactly one server, so a new one replaces the old one,
/// which becomes a workstation.
fn put_device(state: &mut HomelabState, id: Id, device: Device) -> Vec<TargetEntity> {
    let devices = &mut state.system.devices;
    let mut demoted = Vec::new();
    if matches!(device.role, DeviceRole::Server { .. }) {
        for (other, existing) in devices.iter_mut().filter(|(other, _)| **other != id) {
            if let DeviceRole::Server { lan_ip } = existing.role {
                existing.role = DeviceRole::Workstation {
                    lan_ip: Some(lan_ip),
                };
                demoted.push(EntityKey::Device(other.clone()).into());
            }
        }
    }
    devices.insert(id, device);
    demoted
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDevice {
    id: String,
    device: Device,
}

pub async fn add_device(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<NewDevice>,
) -> laravel::Result<Redirect> {
    let id = Id::new(input.id).map_err(|e| invalid(e.to_string()))?;
    let mut device = input.device;
    device.display_name = name(&device.display_name).map_err(error::state)?;
    let summary = format!("Add device {}", device.display_name);
    let meta = current.meta(vec![EntityKey::Device(id.clone())], summary);
    let mutation = repo
        .mutate(
            None,
            move |state, meta| {
                if state.system.devices.contains_key(&id) {
                    return Err(StateError::Rejected(format!("The ID {id} is taken.")));
                }
                meta.targets.extend(put_device(state, id, device));
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    saved(&mutation, "Device added.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateDevice {
    etag: String,
    device: Device,
}

pub async fn update_device(
    current: Current,
    repo: Inject<StateRepo>,
    Params(device): Params<String>,
    Body(input): Body<UpdateDevice>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&device)?;
    let mut device = input.device;
    device.display_name = name(&device.display_name).map_err(error::state)?;
    let summary = format!("Edit device {}", device.display_name);
    let entity = EntityKey::Device(id.clone());
    let mutation = current
        .change(
            &repo,
            entity.clone(),
            input.etag,
            summary,
            move |state, meta| {
                if !state.system.devices.contains_key(&id) {
                    return Err(StateError::NotFound(entity));
                }
                meta.targets.extend(put_device(state, id, device));
                Ok(())
            },
        )
        .await?;
    saved(&mutation, "Device saved.")
}

pub async fn delete_device(
    current: Current,
    repo: Inject<StateRepo>,
    Params(device): Params<String>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&device)?;
    let entity = EntityKey::Device(id.clone());
    let summary = format!("Delete device {id}");
    let mutation = current
        .change(
            &repo,
            entity.clone(),
            input.etag,
            summary,
            move |state, _| {
                let removed = state.system.devices.remove(&id);
                removed.map(drop).ok_or(StateError::NotFound(entity))
            },
        )
        .await?;
    saved(&mutation, "Device deleted.")
}

pub async fn collect_garbage(
    current: Current,
    health: Inject<dyn FleetHealthAdapter>,
) -> laravel::Result<Redirect> {
    let maintenance = &current.state().system.maintenance;
    let report = health
        .collect_garbage(maintenance)
        .await
        .map_err(error::adapter)?;
    tracing::info!(by = %current.user.user_id, freed = report.freed_bytes, "Nix store cleaned");
    let freed = report.freed_bytes >> 30;
    let message = format!("Freed {freed} GiB in the Nix store.");
    inertia::flash("toast", json!({ "type": "success", "message": message }))?;
    Ok(Redirect::back())
}

pub async fn rotate_secret(
    current: Current,
    secrets: Inject<dyn SecretsAdapter>,
    Params(key): Params<String>,
    Body(input): Body<NewPassword>,
) -> laravel::Result<Redirect> {
    let key = Id::new(key).map_err(|e| invalid(e.to_string()))?;
    let value = input.check()?;
    secrets
        .put(&SecretPath::System { key: key.clone() }, value.into())
        .await
        .map_err(error::adapter)?;
    tracing::info!(by = %current.user.user_id, %key, "system secret replaced");
    let toast = json!({ "type": "success", "message": "Secret stored." });
    inertia::flash("toast", toast)?;
    Ok(Redirect::back())
}
