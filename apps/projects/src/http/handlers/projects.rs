//! One project: its page, and changes by its owner or an admin.

use std::mem::discriminant;

use homelab_adapters::ProjectProvisionerAdapter;
use homelab_state_core::{
    CommitMeta, EntityKey, HomelabState, StateError, StateRepo, TargetEntity, guards,
    model::{EnvironmentName, GitEnvironment, Id, Project, ProjectKind, WpEnvironment},
};
use homelab_web::{
    Body, Current, announce,
    cloudflare::start_sync,
    error::{self, invalid},
    input::Deletion,
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{changed, choices, find};
use crate::{http::input, owner::needs_admin, services::ProjectJobs};

#[derive(Serialize)]
struct Details<'a> {
    id: &'a Id,
    etag: String,
    #[serde(flatten)]
    project: &'a Project,
}

pub async fn show(
    current: Current,
    provisioner: Inject<dyn ProjectProvisionerAdapter>,
    jobs: Inject<ProjectJobs>,
    Params(project): Params<String>,
) -> laravel::Result<Page> {
    let (id, project) = find(&current, &project)?;
    let status = provisioner.status(&id).await;
    let status = status
        .inspect_err(|error| tracing::warn!("no status of project {id}: {error}"))
        .ok();
    let component = match project.kind {
        ProjectKind::GitApp { .. } => "GitApp",
        ProjectKind::WordPress { .. } => "WordPress",
    };
    Ok(inertia::render(
        component,
        props! {
            project => Details {
                id: &id,
                etag: current.etag(EntityKey::Project(id.clone()))?,
                project,
            },
            choices => choices(&current),
            // `null` if the server that runs projects cannot be reached.
            status,
            jobs => jobs.status(&id),
        },
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateProject {
    etag: String,
    project: Value,
}

pub async fn update(
    current: Current,
    repo: Inject<StateRepo>,
    Params(project): Params<String>,
    Body(request): Body<UpdateProject>,
) -> laravel::Result<Redirect> {
    let (id, _) = find(&current, &project)?;
    let new = input::project(&request.project)?;
    let summary = format!("Edit project {}", new.display_name);
    let is_admin = current.user.is_admin();
    let target = id.clone();
    let mutation = current
        .change(
            &repo,
            EntityKey::Project(id.clone()),
            request.etag,
            summary,
            move |state, meta| {
                let project = existing(state, &target)?;
                if discriminant(&project.kind) != discriminant(&new.kind) {
                    let message = "A project cannot change into another kind.";
                    return Err(StateError::Rejected(message.into()));
                }
                // Compared with the newest version: the `ETag` just matched.
                if !is_admin && needs_admin(project, &new) {
                    return Err(StateError::AdminRequired);
                }
                let changed = changed_parts(project, &new)?;
                if !changed.is_empty() {
                    meta.summary = format!("{}: {}", meta.summary, changed.join(", "));
                }
                // Both see it in their activity log.
                target_owner(meta, project);
                target_owner(meta, &new);
                *project = new;
                Ok(())
            },
        )
        .await?;
    changed(&mutation, id, "Project saved.").await?;
    Ok(Redirect::back())
}

fn existing<'a>(state: &'a mut HomelabState, id: &Id) -> Result<&'a mut Project, StateError> {
    let project = state.projects.projects.get_mut(id);
    project.ok_or_else(|| StateError::NotFound(EntityKey::Project(id.clone())))
}

fn target_owner(meta: &mut CommitMeta, project: &Project) {
    meta.targets.insert(TargetEntity::user(&project.owner));
}

/// What differs, in words for the activity log.
fn changed_parts(before: &Project, after: &Project) -> Result<Vec<&'static str>, StateError> {
    const PARTS: [(&str, &str); 10] = [
        ("display_name", "name"),
        ("description", "description"),
        ("owner", "owner"),
        ("repo", "repository"),
        ("staging", "staging"),
        ("production", "production"),
        ("ecosystem_roles", "roles"),
        ("internal_bindings", "connections"),
        ("php_version", "PHP version"),
        ("protect_wp_admin", "login protection"),
    ];
    let json = |project: &Project| {
        serde_json::to_value(project).map_err(|e| StateError::Rejected(e.to_string()))
    };
    let (before, after) = (json(before)?, json(after)?);
    let differs = |key: &str| before.get(key) != after.get(key);
    let parts = PARTS.into_iter().filter(|(key, _)| differs(key));
    Ok(parts.map(|(_, name)| name).collect())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentState {
    enabled: bool,
}

/// Turns an environment on or off. This is a delta on the newest state, so it
/// needs no `ETag`.
pub async fn set_state(
    current: Current,
    repo: Inject<StateRepo>,
    Params((project, environment)): Params<(String, String)>,
    Body(EnvironmentState { enabled }): Body<EnvironmentState>,
) -> laravel::Result<Redirect> {
    let (id, project) = find(&current, &project)?;
    let name = match environment.as_str() {
        "staging" => EnvironmentName::Staging,
        "production" => EnvironmentName::Production,
        _ => return Err(laravel::abort(404)),
    };
    let action = if enabled { "on" } else { "off" };
    let summary = format!(
        "Turn {} of project {} {action}",
        name.as_str(),
        project.display_name
    );
    let meta = current.meta(vec![EntityKey::Project(id.clone())], summary);
    let (user, target) = (current.user.clone(), id.clone());
    let mutation = repo
        .mutate(
            None,
            move |state, meta| {
                let project = existing(state, &target)?;
                // It may have got another owner a moment ago.
                if !user.is_admin() && project.owner != user.user_id {
                    return Err(StateError::AdminRequired);
                }
                target_owner(meta, project);
                turn(&mut project.kind, name, enabled)
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    let message = match (name, enabled) {
        (EnvironmentName::Staging, true) => "Staging is turned on.",
        (EnvironmentName::Staging, false) => "Staging is turned off.",
        (EnvironmentName::Production, true) => "Production is turned on.",
        (EnvironmentName::Production, false) => "Production is turned off.",
    };
    changed(&mutation, id, message).await?;
    Ok(Redirect::back())
}

fn turn(kind: &mut ProjectKind, name: EnvironmentName, enabled: bool) -> Result<(), StateError> {
    let not_set_up = || StateError::Rejected("An admin has to set this up first.".into());
    match kind {
        ProjectKind::GitApp {
            staging,
            production,
            ..
        } => {
            let environment = match name {
                EnvironmentName::Staging => staging,
                EnvironmentName::Production => production,
            };
            *environment = match environment.clone() {
                GitEnvironment::Initial => return Err(not_set_up()),
                GitEnvironment::Disabled {
                    branch,
                    domains,
                    exposure,
                }
                | GitEnvironment::Enabled {
                    branch,
                    domains,
                    exposure,
                } if enabled => GitEnvironment::Enabled {
                    branch,
                    domains,
                    exposure,
                },
                GitEnvironment::Disabled {
                    branch,
                    domains,
                    exposure,
                }
                | GitEnvironment::Enabled {
                    branch,
                    domains,
                    exposure,
                } => GitEnvironment::Disabled {
                    branch,
                    domains,
                    exposure,
                },
            };
        }
        ProjectKind::WordPress {
            staging,
            production,
            ..
        } => {
            let environment = match name {
                EnvironmentName::Staging => staging,
                EnvironmentName::Production => production,
            };
            *environment = match environment.clone() {
                WpEnvironment::Initial => return Err(not_set_up()),
                WpEnvironment::Disabled { domains, exposure }
                | WpEnvironment::Enabled { domains, exposure }
                    if enabled =>
                {
                    WpEnvironment::Enabled { domains, exposure }
                }
                WpEnvironment::Disabled { domains, exposure }
                | WpEnvironment::Enabled { domains, exposure } => {
                    WpEnvironment::Disabled { domains, exposure }
                }
            };
        }
    }
    Ok(())
}

/// Admin only. What the project stored on the server is not touched here.
pub async fn destroy(
    current: Current,
    repo: Inject<StateRepo>,
    jobs: Inject<ProjectJobs>,
    Params(project): Params<String>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let (id, project) = find(&current, &project)?;
    if jobs.status(&id).running.is_some() {
        return Err(invalid("Wait until the running job is done."));
    }
    let summary = format!("Delete project {}", project.display_name);
    let target = id.clone();
    let mutation = current
        .change(
            &repo,
            EntityKey::Project(id.clone()),
            input.etag,
            summary,
            move |state, meta| {
                target_owner(meta, existing(state, &target)?);
                guards::delete_project(state, &target)
            },
        )
        .await?;
    jobs.forget(&id);
    start_sync().await?;
    announce(&mutation, "Project deleted.")?;
    Ok(Redirect::to("/"))
}
