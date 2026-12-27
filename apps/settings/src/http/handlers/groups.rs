//! Admin: groups.

use homelab_state_core::{
    EntityKey, StateError, StateRepo, guards,
    model::{Group, Id},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};

use super::{Deletion, name, parse_id};
use crate::{
    error::{self, invalid},
    http::{Body, Current, saved_and_synced},
};

#[derive(Serialize)]
struct GroupRow<'a> {
    id: &'a Id,
    etag: String,
    #[serde(flatten)]
    group: &'a Group,
    members: Vec<&'a str>,
}

pub async fn index(current: Current) -> laravel::Result<Page> {
    let access = &current.state().access;
    let groups = access
        .groups
        .iter()
        .map(|(id, group)| {
            Ok(GroupRow {
                id,
                etag: current.etag(EntityKey::Group(id.clone()))?,
                group,
                members: access
                    .users
                    .values()
                    .filter(|user| user.groups.contains(id))
                    .map(|user| user.display_name.as_str())
                    .collect(),
            })
        })
        .collect::<laravel::Result<Vec<_>>>()?;
    Ok(inertia::render("admin/Groups", props! { groups }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewGroup {
    id: String,
    group: Group,
}

pub async fn store(
    current: Current,
    repo: Inject<StateRepo>,
    Body(input): Body<NewGroup>,
) -> laravel::Result<Redirect> {
    let id = Id::new(input.id).map_err(|e| invalid(e.to_string()))?;
    let mut group = input.group;
    group.display_name = name(&group.display_name).map_err(error::state)?;
    let summary = format!("Add group {}", group.display_name);
    let meta = current.meta(vec![EntityKey::Group(id.clone())], summary);
    let mutation = repo
        .mutate(
            None,
            move |state, _| {
                if state.access.groups.contains_key(&id) {
                    return Err(StateError::Rejected(format!("The ID {id} is taken.")));
                }
                state.access.groups.insert(id, group);
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    saved_and_synced(&mutation, "Group added.").await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateGroup {
    etag: String,
    group: Group,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(group): Params<String>,
    Body(input): Body<UpdateGroup>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&group)?;
    let mut new = input.group;
    new.display_name = name(&new.display_name).map_err(error::state)?;
    let summary = format!("Edit group {}", new.display_name);
    let entity = EntityKey::Group(id.clone());
    let mutation = current
        .change(
            &repo,
            entity.clone(),
            input.etag,
            summary,
            move |state, _| {
                let group = state.access.groups.get_mut(&id);
                *group.ok_or(StateError::NotFound(entity))? = new;
                Ok(())
            },
        )
        .await?;
    saved_and_synced(&mutation, "Group saved.").await
}

pub async fn destroy(
    current: Current,
    repo: Inject<StateRepo>,
    Params(group): Params<String>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&group)?;
    let entity = EntityKey::Group(id.clone());
    let summary = format!("Delete group {id}");
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            guards::delete_group(state, &id)
        })
        .await?;
    saved_and_synced(&mutation, "Group deleted.").await
}
