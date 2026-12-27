//! The list of projects.

use homelab_state_core::model::{EnvironmentName, Exposure, Id, Project, ProjectKind};
use homelab_web::Current;
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::Serialize;

/// Admins choose; everybody else only ever sees their own.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Show {
    Mine,
    Others,
    All,
}

#[laravel::query]
pub struct Filter {
    /// `mine` if left out.
    pub show: Option<String>,
}

#[derive(Serialize)]
struct ProjectCard<'a> {
    id: &'a Id,
    display_name: &'a str,
    description: &'a str,
    kind: &'static str,
    owner: &'a str,
    /// Without the ones that are not set up yet.
    environments: Vec<EnvironmentCard<'a>>,
}

#[derive(Serialize)]
struct EnvironmentCard<'a> {
    name: EnvironmentName,
    enabled: bool,
    host: &'a str,
    is_public: bool,
}

pub async fn index(current: Current, query: Query<Filter>) -> Page {
    let show = match query.show.as_deref() {
        Some("others") if current.user.is_admin() => Show::Others,
        Some("all") if current.user.is_admin() => Show::All,
        _ => Show::Mine,
    };
    let state = current.state();
    let is_shown = |project: &Project| {
        let is_own = project.owner == current.user.user_id;
        match show {
            Show::Mine => is_own,
            Show::Others => !is_own,
            Show::All => true,
        }
    };
    let projects: Vec<_> = state
        .projects
        .projects
        .iter()
        .filter(|(_, project)| is_shown(project))
        .map(|(id, project)| ProjectCard {
            id,
            display_name: &project.display_name,
            description: &project.description,
            kind: match project.kind {
                ProjectKind::GitApp { .. } => "git_app",
                ProjectKind::WordPress { .. } => "wordpress",
            },
            owner: state
                .access
                .users
                .get(&project.owner)
                .map_or(project.owner.as_str(), |owner| &owner.display_name),
            environments: project
                .configured_environments()
                .into_iter()
                .map(|environment| EnvironmentCard {
                    name: environment.name,
                    enabled: environment.enabled,
                    host: &environment.domains.canonical,
                    is_public: *environment.exposure == Exposure::CloudflarePublic,
                })
                .collect(),
        })
        .collect();
    inertia::render("Dashboard", props! { projects, show })
}
