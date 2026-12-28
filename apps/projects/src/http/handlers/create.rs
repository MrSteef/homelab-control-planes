//! Admin: new projects.

use homelab_state_core::{EntityKey, StateError, StateRepo, TargetEntity};
use homelab_web::{Body, Current, error, input::new_id};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::Deserialize;
use serde_json::Value;

use super::{changed, choices};
use crate::http::input;

pub async fn show(current: Current) -> Page {
    inertia::render("admin/New", props! { choices => choices(&current) })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewProject {
    id: String,
    project: Value,
}

pub async fn store(
    current: Current,
    repo: Inject<StateRepo>,
    Body(mut request): Body<NewProject>,
) -> laravel::Result<Redirect> {
    let id = new_id(request.id)?;
    if let Some(fields) = request.project.as_object_mut()
        && fields.get("kind").is_some_and(|kind| kind == "wordpress")
    {
        // Safe unless an admin decides otherwise.
        fields.entry("protect_wp_admin").or_insert(true.into());
    }
    let project = input::project(&request.project)?;
    let summary = format!("Add project {}", project.display_name);
    let mut meta = current.meta(vec![EntityKey::Project(id.clone())], summary);
    meta.targets.insert(TargetEntity::user(&project.owner));
    let new = id.clone();
    let mutation = repo
        .mutate(
            None,
            move |state, _| {
                if state.projects.projects.contains_key(&new) {
                    return Err(StateError::Rejected(format!("The ID {new} is taken.")));
                }
                state.projects.projects.insert(new, project);
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    let page = format!("/projects/{id}");
    changed(&mutation, id, "Project added.").await?;
    Ok(Redirect::to(page))
}
