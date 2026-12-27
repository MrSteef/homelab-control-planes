pub mod create;
pub mod dashboard;
pub mod jobs;
pub mod projects;

use homelab_state_core::{
    EntityKey, HomelabState, Mutation, StateError,
    model::{Id, Project, User},
};
use homelab_web::{
    Current, announce,
    cloudflare::start_sync,
    error,
    input::{UserOption, parse_id, user_options},
};
use serde::Serialize;

use crate::services::{Work, start};

/// The project in the path of a request, if the user may work on it.
fn find<'a>(current: &'a Current, project: &str) -> laravel::Result<(Id, &'a Project)> {
    let id = parse_id(project)?;
    let found = current.state().projects.projects.get(&id);
    match found {
        Some(project) if current.user.is_admin() || project.owner == current.user.user_id => {
            Ok((id, project))
        }
        None if current.user.is_admin() => {
            Err(error::state(StateError::NotFound(EntityKey::Project(id))))
        }
        // The same answer whether it exists or not.
        _ => Err(laravel::abort_with(
            403,
            "This is not one of your projects.",
        )),
    }
}

/// Everything that follows a change: Cloudflare and the server catch up in the
/// background. The commit stays if they cannot.
async fn changed<T: Sync>(
    mutation: &Mutation<T>,
    project: Id,
    message: &str,
) -> laravel::Result<()> {
    if mutation.commit.is_some() {
        start(project, Work::Provision).await?;
        start_sync().await?;
    }
    announce(mutation, message)
}

#[derive(Serialize)]
struct GroupOption<'a> {
    id: &'a Id,
    display_name: &'a str,
}

/// What the forms for a project offer to choose from.
#[derive(Serialize)]
struct Choices<'a> {
    groups: Vec<GroupOption<'a>>,
    users: Vec<UserOption<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    admin: Option<AdminChoices<'a>>,
}

#[derive(Serialize)]
struct AdminChoices<'a> {
    /// Users who may own a project.
    owners: Vec<&'a Id>,
    /// Users whose mail a project can use.
    mail_users: Vec<&'a Id>,
    zones: Vec<&'a str>,
}

fn choices(current: &Current) -> Choices<'_> {
    let state = current.state();
    Choices {
        groups: state
            .access
            .groups
            .iter()
            .map(|(id, group)| GroupOption {
                id,
                display_name: &group.display_name,
            })
            .collect(),
        users: user_options(state),
        admin: current.user.is_admin().then(|| AdminChoices {
            owners: users_where(state, |user| user.features.projects),
            mail_users: users_where(state, |user| user.features.email_sync),
            zones: state.system.domains.zones.iter().collect(),
        }),
    }
}

fn users_where(state: &HomelabState, has: impl Fn(&User) -> bool) -> Vec<&Id> {
    let users = state.access.users.iter();
    users
        .filter(|(_, user)| has(user))
        .map(|(id, _)| id)
        .collect()
}
