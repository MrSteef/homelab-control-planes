//! Admin: settings profiles and who deviates from them.

use homelab_state_core::{
    EntityKey, StateError, StateRepo, TargetEntity,
    cascade::{CascadeMode, SettingDeviation},
    guards,
    model::{Id, SettingKey, SettingsProfile, SettingsValues},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use super::{Deletion, name, parse_id, settings::setting_name};
use crate::{
    error::{self, invalid},
    http::{Body, Current, saved},
};

#[derive(Serialize)]
struct ProfileRow<'a> {
    id: &'a Id,
    etag: String,
    is_default: bool,
    #[serde(flatten)]
    profile: &'a SettingsProfile,
    users: Vec<Member<'a>>,
}

#[derive(Serialize)]
struct Member<'a> {
    id: &'a Id,
    etag: String,
    display_name: &'a str,
    enabled: bool,
    settings: Vec<SettingDeviation>,
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let state = current.state();
    let file = &state.settings;
    let mut profiles = Vec::new();
    for (id, profile) in &file.profiles {
        let mut users = Vec::new();
        for (user_id, user) in &state.access.users {
            if file.resolve_user(user_id).map_err(error::state)?.profile != *id {
                continue;
            }
            users.push(Member {
                id: user_id,
                etag: current.etag(EntityKey::SettingsUser(user_id.clone()))?,
                display_name: &user.display_name,
                enabled: user.enabled,
                settings: file.deviations(user_id).map_err(error::state)?,
            });
        }
        profiles.push(ProfileRow {
            id,
            etag: current.etag(EntityKey::SettingsProfile(id.clone()))?,
            is_default: *id == file.default_profile,
            profile,
            users,
        });
    }
    Ok(inertia::render(
        "admin/Profiles",
        props! {
            profiles,
            default_etag => current.etag(EntityKey::SettingsDefault)?,
        },
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewProfile {
    id: String,
    display_name: String,
    values: SettingsValues,
}

pub async fn store(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<NewProfile>,
) -> laravel::Result<Redirect> {
    let id = Id::new(input.id).map_err(|e| invalid(e.to_string()))?;
    let profile = SettingsProfile {
        display_name: name(&input.display_name).map_err(error::state)?,
        values: input.values,
    };
    let summary = format!("Add settings profile {}", profile.display_name);
    let meta = current.meta(vec![EntityKey::SettingsProfile(id.clone())], summary);
    let mutation = repo
        .mutate(
            None,
            move |state, _| {
                if state.settings.profiles.contains_key(&id) {
                    return Err(StateError::Rejected(format!("The ID {id} is taken.")));
                }
                state.settings.profiles.insert(id, profile);
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    saved(&mutation, "Profile added.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateProfile {
    etag: String,
    display_name: String,
    values: SettingsValues,
    /// What the changed values do to the users of this profile.
    mode: CascadeMode,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(profile): Params<String>,
    Body(input): Body<UpdateProfile>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&profile)?;
    let display_name = name(&input.display_name).map_err(error::state)?;
    let entity = EntityKey::SettingsProfile(id.clone());
    let summary = format!("Edit settings profile {display_name}");
    let mutation = current
        .change(
            &repo,
            entity.clone(),
            input.etag,
            summary,
            move |state, meta| {
                let profile = state
                    .settings
                    .profiles
                    .get_mut(&id)
                    .ok_or(StateError::NotFound(entity))?;
                profile.display_name = display_name;
                let before = profile.values.clone();
                let mut changed = Vec::new();
                for key in SettingKey::ALL {
                    let value = input.values.get(key);
                    if value == before.get(key) {
                        continue;
                    }
                    changed.push(setting_name(key));
                    let outcome = state
                        .settings
                        .cascade(&state.access, &id, value, input.mode)?;
                    meta.targets.extend(outcome.targets);
                }
                if !changed.is_empty() {
                    let effect = match input.mode {
                        CascadeMode::ProfileOnly => "for new users only",
                        CascadeMode::SyncBase => "and update its users",
                        CascadeMode::ForceSync => "and overwrite the choices of its users",
                    };
                    meta.summary = format!("{}: {} {effect}", meta.summary, changed.join(", "));
                }
                Ok(())
            },
        )
        .await?;
    saved(&mutation, "Profile saved.")
}

pub async fn destroy(
    current: Current,
    repo: Inject<StateRepo>,
    Params(profile): Params<String>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&profile)?;
    let entity = EntityKey::SettingsProfile(id.clone());
    let summary = format!("Delete settings profile {id}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            guards::delete_settings_profile(state, &id)
        })
        .await?;
    saved(&mutation, "Profile deleted.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefaultProfile {
    etag: String,
    profile: Id,
}

/// Users without an entry of their own follow along, so they are affected.
pub async fn set_default(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<DefaultProfile>,
) -> laravel::Result<Redirect> {
    let id = input.profile;
    let summary = format!("Make {id} the default settings profile");
    let mutation = current
        .change(
            &repo,
            EntityKey::SettingsDefault,
            input.etag,
            summary,
            move |state, meta| {
                let implicit = state
                    .access
                    .users
                    .keys()
                    .filter(|user| !state.settings.users.contains_key(*user))
                    .map(TargetEntity::user);
                meta.targets.extend(implicit);
                state.settings.default_profile = id;
                Ok(())
            },
        )
        .await?;
    saved(&mutation, "Default profile changed.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    etag: String,
}

/// Moves a user to this profile. Their own choices stay.
pub async fn assign(
    current: Current,
    repo: Inject<StateRepo>,
    Params((profile, user)): Params<(String, String)>,
    Body(input): Body<Assignment>,
) -> laravel::Result<Redirect> {
    let (profile, id) = (parse_id(&profile)?, parse_id(&user)?);
    current.may_manage(&id)?;
    let entity = EntityKey::SettingsUser(id.clone());
    let summary = format!("Move user {id} to settings profile {profile}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            let missing = || StateError::NotFound(EntityKey::SettingsProfile(profile.clone()));
            let base = state.settings.profiles.get(&profile).ok_or_else(missing)?;
            let base = base.values.clone();
            let entry = state.settings.materialize_user(&id)?;
            entry.base = base;
            entry.profile = profile;
            Ok(())
        })
        .await?;
    saved(&mutation, "User moved.")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sync {
    etag: String,
    /// All settings if left out.
    key: Option<SettingKey>,
}

/// Makes a user's settings equal to the profile again.
pub async fn sync(
    current: Current,
    repo: Inject<StateRepo>,
    Params((profile, user)): Params<(String, String)>,
    Body(input): Body<Sync>,
) -> laravel::Result<Redirect> {
    let (profile, id) = (parse_id(&profile)?, parse_id(&user)?);
    current.may_manage(&id)?;
    let entity = EntityKey::SettingsUser(id.clone());
    let what = input.key.map_or("all settings", setting_name);
    let summary = format!("Sync {what} of user {id} to settings profile {profile}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            let mut entry = state.settings.resolve_user(&id)?;
            let values = match state.settings.profiles.get(&profile) {
                Some(found) if entry.profile == profile => found.values.clone(),
                _ => {
                    return Err(StateError::Rejected(format!(
                        "{id} does not use the profile {profile}."
                    )));
                }
            };
            let keys = input
                .key
                .map_or_else(|| SettingKey::ALL.to_vec(), |key| vec![key]);
            for key in keys {
                entry.base.set(values.get(key));
                entry.overrides.clear(key);
            }
            // Someone without an entry is in sync by definition.
            if let Some(existing) = state.settings.users.get_mut(&id) {
                *existing = entry;
            }
            Ok(())
        })
        .await?;
    saved(&mutation, "Synced to the profile.")
}
