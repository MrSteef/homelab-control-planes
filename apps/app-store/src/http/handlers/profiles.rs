//! Admin: app profiles and who deviates from them.

use std::collections::{BTreeMap, BTreeSet};

use homelab_adapters::PackageCatalogAdapter;
use homelab_state_core::{
    EntityKey, HomelabState, StateError, StateRepo, TargetEntity,
    cascade::{CascadeMode, DeviationStatus, PackageChange},
    guards,
    model::{AppsProfile, AppsUser, Id, PackageName, PackageSet},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use super::parse_id;
use crate::{
    error::{self, invalid},
    http::{Body, Current, saved},
};

/// Trims a name for people to read, and refuses an empty one.
fn name(value: &str) -> laravel::Result<String> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 100 || value.contains(char::is_control) {
        return Err(invalid("A name needs 1 to 100 characters."));
    }
    Ok(value.to_owned())
}

#[derive(Serialize)]
struct ProfileRow<'a> {
    id: &'a Id,
    etag: String,
    is_default: bool,
    #[serde(flatten)]
    profile: &'a AppsProfile,
    users: Vec<Member<'a>>,
}

#[derive(Serialize)]
struct Member<'a> {
    id: &'a Id,
    etag: String,
    display_name: &'a str,
    enabled: bool,
    #[serde(flatten)]
    deviation: Deviation,
}

/// How the apps of a user differ from the profile.
#[derive(Serialize)]
struct Deviation {
    /// The one that needs the most attention.
    status: DeviationStatus,
    /// Chosen by the user.
    add: PackageSet,
    remove: PackageSet,
    /// Changes to the profile that the user did not get.
    missed_add: PackageSet,
    missed_remove: PackageSet,
}

impl Deviation {
    fn of(state: &HomelabState, user: &Id) -> Result<Self, StateError> {
        let entry = state.apps.resolve_user(user)?;
        let (mut missed_add, mut missed_remove) = (PackageSet::default(), PackageSet::default());
        for deviation in state.apps.deviations(user)? {
            if deviation.status == DeviationStatus::OutdatedDefault {
                let missed = if deviation.in_profile {
                    &mut missed_add
                } else {
                    &mut missed_remove
                };
                missed.insert(deviation.package);
            }
        }
        let status = if !entry.add.is_empty() || !entry.remove.is_empty() {
            DeviationStatus::UserOverride
        } else if !missed_add.is_empty() || !missed_remove.is_empty() {
            DeviationStatus::OutdatedDefault
        } else {
            DeviationStatus::InSync
        };
        Ok(Self {
            status,
            add: entry.add,
            remove: entry.remove,
            missed_add,
            missed_remove,
        })
    }
}

pub async fn index(
    current: Current,
    catalog: Inject<dyn PackageCatalogAdapter>,
) -> laravel::Result<Page> {
    let state = current.state();
    let file = &state.apps;
    let mut profiles = Vec::new();
    for (id, profile) in &file.profiles {
        let mut users = Vec::new();
        for (user_id, user) in &state.access.users {
            if file.resolve_user(user_id).map_err(error::state)?.profile != *id {
                continue;
            }
            users.push(Member {
                id: user_id,
                etag: current.etag(EntityKey::AppsUser(user_id.clone()))?,
                display_name: &user.display_name,
                enabled: user.enabled,
                deviation: Deviation::of(state, user_id).map_err(error::state)?,
            });
        }
        profiles.push(ProfileRow {
            id,
            etag: current.etag(EntityKey::AppsProfile(id.clone()))?,
            is_default: *id == file.default_profile,
            profile,
            users,
        });
    }

    let profile_packages = file.profiles.values().map(|profile| &profile.packages);
    let user_packages = file
        .users
        .values()
        .flat_map(|user| [&user.base_packages, &user.add]);
    let used: BTreeSet<_> = profile_packages
        .chain(user_packages)
        .flat_map(|packages| packages.iter())
        .collect();
    let mut names = BTreeMap::new();
    for attr in used {
        if let Some(package) = catalog.get(attr).await.map_err(|e| error::adapter(&e))? {
            names.insert(attr, package.name);
        }
    }

    Ok(inertia::render(
        "admin/Profiles",
        props! {
            profiles,
            // How the catalog calls the packages that it knows.
            names,
            default_etag => current.etag(EntityKey::AppsDefault)?,
        },
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewProfile {
    id: String,
    display_name: String,
    /// In any order.
    packages: Vec<PackageName>,
}

pub async fn store(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<NewProfile>,
) -> laravel::Result<Redirect> {
    let id = Id::new(input.id).map_err(|e| invalid(e.to_string()))?;
    let profile = AppsProfile {
        display_name: name(&input.display_name)?,
        packages: input.packages.into_iter().collect(),
    };
    let summary = format!("Add app profile {}", profile.display_name);
    let meta = current.meta(vec![EntityKey::AppsProfile(id.clone())], summary);
    let mutation = repo
        .mutate(
            None,
            move |state, _| {
                if state.apps.profiles.contains_key(&id) {
                    return Err(StateError::Rejected(format!("The ID {id} is taken.")));
                }
                state.apps.profiles.insert(id, profile);
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    saved(&mutation, "Profile added.").await
}

/// What has to be added and removed to get from the packages of `profile` to
/// `packages`.
fn changes(
    state: &HomelabState,
    profile: &Id,
    packages: &PackageSet,
) -> Result<Vec<PackageChange>, StateError> {
    let missing = || StateError::NotFound(EntityKey::AppsProfile(profile.clone()));
    let before = &state
        .apps
        .profiles
        .get(profile)
        .ok_or_else(missing)?
        .packages;
    let added = packages.difference(before).cloned().map(PackageChange::Add);
    let removed = before.difference(packages).cloned();
    Ok(added.chain(removed.map(PackageChange::Remove)).collect())
}

fn cascade(
    state: &mut HomelabState,
    profile: &Id,
    changes: &[PackageChange],
    mode: CascadeMode,
) -> Result<BTreeSet<TargetEntity>, StateError> {
    let mut targets = BTreeSet::new();
    for change in changes {
        let outcome = state.apps.cascade(&state.access, profile, change, mode)?;
        targets.extend(outcome.targets);
    }
    Ok(targets)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateProfile {
    etag: String,
    display_name: String,
    /// All packages after the change, in any order.
    packages: Vec<PackageName>,
    /// What the changed packages do to the users of this profile.
    mode: CascadeMode,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(profile): Params<String>,
    Body(input): Body<UpdateProfile>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&profile)?;
    let display_name = name(&input.display_name)?;
    let packages: PackageSet = input.packages.into_iter().collect();
    let entity = EntityKey::AppsProfile(id.clone());
    let summary = format!("Edit app profile {display_name}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, meta| {
            let changes = changes(state, &id, &packages)?;
            meta.targets
                .extend(cascade(state, &id, &changes, input.mode)?);
            if let Some(profile) = state.apps.profiles.get_mut(&id) {
                profile.display_name = display_name;
            }
            if !changes.is_empty() {
                let changes: Vec<_> = changes
                    .iter()
                    .map(|change| match change {
                        PackageChange::Add(package) => format!("+{package}"),
                        PackageChange::Remove(package) => format!("-{package}"),
                    })
                    .collect();
                let effect = match input.mode {
                    CascadeMode::ProfileOnly => "for new users only",
                    CascadeMode::SyncBase => "and update its users",
                    CascadeMode::ForceSync => "and overwrite the choices of its users",
                };
                meta.summary = format!("{}: {} {effect}", meta.summary, changes.join(" "));
            }
            Ok(())
        })
        .await?;
    saved(&mutation, "Profile saved.").await
}

#[laravel::query]
pub struct Packages {
    /// All packages after the change, separated by commas.
    pub packages: String,
}

/// Display names of the users that a change would reach.
#[derive(Serialize)]
pub struct Effect {
    /// Their installed apps change.
    changed: Vec<String>,
    /// Subset of `changed`: against their own choice.
    overruled: Vec<String>,
}

#[derive(Serialize)]
pub struct Preview {
    profile_only: Effect,
    sync_base: Effect,
    force_sync: Effect,
}

/// Tries each mode on a copy of the state.
pub async fn preview(
    current: Current,
    Params(profile): Params<String>,
    query: Query<Packages>,
) -> laravel::Result<Json<Preview>> {
    let id = parse_id(&profile)?;
    let packages = query
        .packages
        .split(',')
        .filter(|package| !package.is_empty())
        .map(PackageName::new)
        .collect::<Result<PackageSet, _>>()
        .map_err(|e| invalid(e.to_string()))?;
    let before = current.state();
    let changes = changes(before, &id, &packages).map_err(error::state)?;

    let attempt = |mode| -> laravel::Result<HomelabState> {
        let mut state = before.clone();
        cascade(&mut state, &id, &changes, mode).map_err(error::state)?;
        Ok(state)
    };
    let differing = |from: &HomelabState, to: &HomelabState| -> laravel::Result<Vec<String>> {
        let mut names = Vec::new();
        for (id, user) in before.access.users.iter().filter(|(_, user)| user.enabled) {
            let apps = |state: &HomelabState| state.apps.resolve_user(id).map_err(error::state);
            if apps(from)?.effective() != apps(to)?.effective() {
                names.push(user.display_name.clone());
            }
        }
        Ok(names)
    };
    let profile_only = attempt(CascadeMode::ProfileOnly)?;
    let sync_base = attempt(CascadeMode::SyncBase)?;
    let force_sync = attempt(CascadeMode::ForceSync)?;
    Ok(Json(Preview {
        profile_only: Effect {
            changed: differing(before, &profile_only)?,
            overruled: Vec::new(),
        },
        sync_base: Effect {
            changed: differing(before, &sync_base)?,
            overruled: Vec::new(),
        },
        force_sync: Effect {
            changed: differing(before, &force_sync)?,
            overruled: differing(&sync_base, &force_sync)?,
        },
    }))
}

/// The version of the entity that is being changed or deleted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Version {
    etag: String,
}

pub async fn destroy(
    current: Current,
    repo: Inject<StateRepo>,
    Params(profile): Params<String>,
    Body(input): Body<Version>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&profile)?;
    let entity = EntityKey::AppsProfile(id.clone());
    let summary = format!("Delete app profile {id}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            guards::delete_apps_profile(state, &id)
        })
        .await?;
    saved(&mutation, "Profile deleted.").await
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
    let entity = EntityKey::AppsDefault;
    let summary = format!("Make {id} the default app profile");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, meta| {
            let implicit = state
                .access
                .users
                .keys()
                .filter(|user| !state.apps.users.contains_key(*user))
                .map(TargetEntity::user);
            meta.targets.extend(implicit);
            state.apps.default_profile = id;
            Ok(())
        })
        .await?;
    saved(&mutation, "Default profile changed.").await
}

/// Moves a user to this profile. Their own choices stay.
pub async fn assign(
    current: Current,
    repo: Inject<StateRepo>,
    Params((profile, user)): Params<(String, String)>,
    Body(input): Body<Version>,
) -> laravel::Result<Redirect> {
    let (profile, id) = (parse_id(&profile)?, parse_id(&user)?);
    current.may_manage(&id)?;
    let entity = EntityKey::AppsUser(id.clone());
    let summary = format!("Move user {id} to app profile {profile}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            let missing = || StateError::NotFound(EntityKey::AppsProfile(profile.clone()));
            let base = state.apps.profiles.get(&profile).ok_or_else(missing)?;
            let base = base.packages.clone();
            let entry = state.apps.materialize_user(&id)?;
            entry.rebase(base);
            entry.profile = profile;
            Ok(())
        })
        .await?;
    saved(&mutation, "User moved.").await
}

/// Makes the apps of a user equal to the profile again.
pub async fn sync(
    current: Current,
    repo: Inject<StateRepo>,
    Params((profile, user)): Params<(String, String)>,
    Body(input): Body<Version>,
) -> laravel::Result<Redirect> {
    let (profile, id) = (parse_id(&profile)?, parse_id(&user)?);
    current.may_manage(&id)?;
    let entity = EntityKey::AppsUser(id.clone());
    let summary = format!("Sync user {id} to app profile {profile}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            let base_packages = match state.apps.profiles.get(&profile) {
                Some(found) if state.apps.resolve_user(&id)?.profile == profile => {
                    found.packages.clone()
                }
                _ => {
                    return Err(StateError::Rejected(format!(
                        "{id} does not use the profile {profile}."
                    )));
                }
            };
            // Someone without an entry is in sync by definition.
            if let Some(entry) = state.apps.users.get_mut(&id) {
                *entry = AppsUser {
                    profile,
                    base_packages,
                    add: PackageSet::default(),
                    remove: PackageSet::default(),
                };
            }
            Ok(())
        })
        .await?;
    saved(&mutation, "Synced to the profile.").await
}
