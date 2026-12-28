//! Admin: users.

use std::collections::BTreeMap;

use homelab_adapters::{SecretsAdapter, secrets::SecretPath};
use homelab_state_core::{
    EntityKey, StateError, StateRepo, guards,
    model::{Features, Id, NasAccess, ProjectKind, User, UserRole},
    orphans,
};
use homelab_web::{
    Body, Current,
    cloudflare::saved_and_synced,
    error::{self, invalid},
    input::{Deletion, checked_name, parse_id},
    saved,
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct UserRow<'a> {
    id: &'a Id,
    etag: String,
    #[serde(flatten)]
    user: &'a User,
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let state = current.state();
    let users = state
        .access
        .users
        .iter()
        .map(|(id, user)| {
            Ok(UserRow {
                id,
                etag: current.etag(EntityKey::User(id.clone()))?,
                user,
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    // The roles that each project offers.
    let project_roles: BTreeMap<&Id, &Vec<Id>> = state
        .projects
        .projects
        .iter()
        .filter_map(|(id, project)| match &project.kind {
            ProjectKind::GitApp {
                ecosystem_roles, ..
            } if !ecosystem_roles.is_empty() => Some((id, ecosystem_roles)),
            _ => None,
        })
        .collect();
    let orphans = orphans::find_orphans(state);
    Ok(inertia::render(
        "admin/Users",
        props! {
            users,
            groups => &state.access.groups,
            project_roles,
            orphans => orphans.settings.union(&orphans.apps).collect::<Vec<_>>(),
        },
    ))
}

/// A user without the inboxes, which have their own page.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UserForm {
    display_name: String,
    email: String,
    role: UserRole,
    enabled: bool,
    groups: Vec<Id>,
    features: Features,
    shared_nas_access: BTreeMap<Id, NasAccess>,
    ecosystem_roles: BTreeMap<Id, Vec<Id>>,
}

impl UserForm {
    fn into_user(self) -> Result<User, StateError> {
        Ok(User {
            display_name: checked_name(&self.display_name)?,
            email: self.email.trim().to_lowercase(),
            role: self.role,
            enabled: self.enabled,
            groups: self.groups,
            features: self.features,
            shared_nas_access: self.shared_nas_access,
            ecosystem_roles: self.ecosystem_roles,
            inboxes: Vec::new(),
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewUser {
    id: String,
    user: UserForm,
}

pub async fn store(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<NewUser>,
) -> laravel::Result<Redirect> {
    let id = Id::new(input.id).map_err(|e| invalid(e.to_string()))?;
    let user = input.user.into_user().map_err(error::state)?;
    let summary = format!("Add user {}", user.display_name);
    let mutation = repo
        .mutate(
            None,
            {
                let id = id.clone();
                move |state, _| {
                    if state.access.users.contains_key(&id) {
                        return Err(StateError::Rejected(format!("The ID {id} is taken.")));
                    }
                    // Leftovers of an earlier user with this ID.
                    state.settings.users.remove(&id);
                    state.apps.users.remove(&id);
                    state.access.users.insert(id, user);
                    Ok(())
                }
            },
            current.meta(vec![EntityKey::User(id)], summary),
        )
        .await
        .map_err(error::state)?;
    saved_and_synced(&mutation, "User added.").await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateUser {
    etag: String,
    user: UserForm,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(user): Params<String>,
    Body(input): Body<UpdateUser>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&user)?;
    let new = input.user.into_user().map_err(error::state)?;
    let summary = format!("Edit user {}", new.display_name);
    let entity = EntityKey::User(id.clone());
    let mutation = current
        .change(
            &repo,
            entity.clone(),
            input.etag,
            summary,
            move |state, meta| {
                let was_enabled = state.access.users.get(&id).is_some_and(|u| u.enabled);
                if was_enabled && !new.enabled {
                    guards::disable_user(state, &id)?;
                }
                let user = state
                    .access
                    .users
                    .get_mut(&id)
                    .ok_or(StateError::NotFound(entity))?;
                if was_enabled != new.enabled {
                    let verb = if new.enabled { "Enable" } else { "Disable" };
                    meta.summary = format!("{verb} user {}", new.display_name);
                }
                let inboxes = std::mem::take(&mut user.inboxes);
                *user = User { inboxes, ..new };
                Ok(())
            },
        )
        .await?;
    saved_and_synced(&mutation, "User saved.").await
}

pub async fn destroy(
    current: Current,
    repo: Inject<StateRepo>,
    secrets: Inject<dyn SecretsAdapter>,
    Params(user): Params<String>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&user)?;
    let entity = EntityKey::User(id.clone());
    let mutation = current
        .change(&repo, entity, input.etag, format!("Delete user {id}"), {
            let id = id.clone();
            move |state, _| {
                let inboxes = state.access.users.get(&id).map(|user| user.inboxes.clone());
                guards::delete_user(state, &id)?;
                Ok(inboxes.unwrap_or_default())
            }
        })
        .await?;
    let inboxes = mutation.value.iter().map(|inbox| SecretPath::Inbox {
        user: id.clone(),
        inbox: inbox.id.clone(),
    });
    let chromebook = SecretPath::ChromebookPasswordHash { user: id.clone() };
    for path in inboxes.chain([chromebook]) {
        if let Err(error) = secrets.delete(&path).await {
            tracing::error!("cannot delete {path}: {error}");
        }
    }
    saved_and_synced(&mutation, "User deleted.").await
}

pub async fn prune_orphans(current: Current, repo: Inject<StateRepo>) -> laravel::Result<Redirect> {
    let mutation = repo
        .mutate(
            None,
            |state, meta| {
                meta.targets = orphans::prune_orphans(state).targets();
                Ok(())
            },
            current.meta(Vec::new(), "Remove leftovers of deleted users"),
        )
        .await
        .map_err(error::state)?;
    saved(&mutation, "Leftovers removed.")
}
