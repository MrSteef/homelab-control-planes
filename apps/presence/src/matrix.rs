//! Combines the sightings with the users, devices and web apps that exist.

use std::collections::BTreeMap;

use homelab_adapters::presence::{
    Cell, Column, DeviceSync, Grid, Matrix, Recency, Row, TargetType, UserDevices,
};
use homelab_state_core::{
    HomelabState,
    model::{CoreService, Id},
};

use crate::store::Sighting;

/// Starts the `target_id` of a project, so that a project called `ai` is not
/// mistaken for the core service.
const PROJECT_PREFIX: &str = "project:";

/// Whether heartbeats for this target make sense.
#[must_use]
pub fn target_exists(state: &HomelabState, target_type: TargetType, target_id: &str) -> bool {
    match target_type {
        TargetType::Device => state.system.devices.contains_key(target_id),
        TargetType::WebApp => target_id.strip_prefix(PROJECT_PREFIX).map_or_else(
            || CoreService::ALL.iter().any(|s| s.as_str() == target_id),
            |project| state.projects.projects.contains_key(project),
        ),
    }
}

fn devices(state: &HomelabState) -> Vec<(String, String)> {
    let devices = state.system.devices.iter();
    devices
        .map(|(id, device)| (id.to_string(), device.display_name.clone()))
        .collect()
}

/// The core services, then the projects that are online.
fn web_apps(state: &HomelabState) -> Vec<(String, String)> {
    let services = CoreService::ALL.iter().map(|service| {
        (
            service.as_str().to_owned(),
            service_name(*service).to_owned(),
        )
    });
    let projects = state
        .projects
        .projects
        .iter()
        .filter(|(_, project)| project.configured_environments().iter().any(|e| e.enabled))
        .map(|(id, project)| {
            (
                format!("{PROJECT_PREFIX}{id}"),
                project.display_name.clone(),
            )
        });
    services.chain(projects).collect()
}

const fn service_name(service: CoreService) -> &'static str {
    match service {
        CoreService::Settings => "Settings",
        CoreService::AppStore => "App Store",
        CoreService::Ai => "AI Chat",
        CoreService::Nas => "NAS",
        CoreService::Photos => "Photos",
        CoreService::Desktop => "Web Desktop",
        CoreService::Code => "Code",
        CoreService::Projects => "Projects",
        CoreService::Identity => "Identity",
        CoreService::Git => "Git",
        CoreService::Vault => "Vault",
        CoreService::Ntfy => "Notifications",
    }
}

fn grid(
    state: &HomelabState,
    targets: &[(String, String)],
    sightings: &[Sighting],
    now: i64,
) -> Grid {
    let by_place: BTreeMap<(&str, &str), i64> = sightings
        .iter()
        .map(|s| {
            let place = (s.user_id.as_str(), s.target_id.as_str());
            (place, s.last_seen_at)
        })
        .collect();
    let seen = |user: &str, target: &str| by_place.get(&(user, target)).copied();
    let users = &state.access.users;
    let rows = users
        .iter()
        .map(|(id, user)| {
            let times: Vec<_> = targets
                .iter()
                .map(|(target, _)| seen(id.as_str(), target))
                .collect();
            let last_seen_at = times.iter().copied().flatten().max();
            Row {
                user_id: id.clone(),
                display_name: user.display_name.clone(),
                enabled: user.enabled,
                last_seen_at,
                recency: Recency::of(last_seen_at, now),
                cells: times
                    .into_iter()
                    .map(|last_seen_at| Cell {
                        last_seen_at,
                        recency: Recency::of(last_seen_at, now),
                    })
                    .collect(),
            }
        })
        .collect();
    let columns = targets
        .iter()
        .map(|(target, name)| {
            let last_seen_at = users
                .keys()
                .filter_map(|id| seen(id.as_str(), target))
                .max();
            Column {
                target_id: target.clone(),
                display_name: name.clone(),
                last_seen_at,
                recency: Recency::of(last_seen_at, now),
                // Sightings are sorted latest first.
                device_commit_sha: sightings
                    .iter()
                    .filter(|s| s.target_id == *target)
                    .find_map(|s| s.device_commit_sha.clone()),
            }
        })
        .collect();
    Grid { columns, rows }
}

/// `devices` and `web_apps` are the sightings of each type, latest first.
/// Sightings of deleted users, devices and projects are left out.
#[must_use]
pub fn matrix(
    state: &HomelabState,
    device_sightings: &[Sighting],
    web_app_sightings: &[Sighting],
    now: i64,
) -> Matrix {
    Matrix {
        generated_at: now,
        devices: grid(state, &devices(state), device_sightings, now),
        web_apps: grid(state, &web_apps(state), web_app_sightings, now),
    }
}

/// `None` if the user does not exist.
#[must_use]
pub fn user_devices(
    state: &HomelabState,
    user: &str,
    sightings: Vec<Sighting>,
    now: i64,
) -> Option<UserDevices> {
    state.access.users.get(user)?;
    let devices = sightings
        .into_iter()
        .filter(|sighting| sighting.user_id == user)
        .filter_map(|sighting| {
            let (id, device): (&Id, _) = state
                .system
                .devices
                .get_key_value(sighting.target_id.as_str())?;
            Some(DeviceSync {
                device_id: id.clone(),
                display_name: device.display_name.clone(),
                last_seen_at: sighting.last_seen_at,
                recency: Recency::of(Some(sighting.last_seen_at), now),
                device_commit_sha: sighting.device_commit_sha,
            })
        })
        .collect();
    Some(UserDevices { devices })
}
