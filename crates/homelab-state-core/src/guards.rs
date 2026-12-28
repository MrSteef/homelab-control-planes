//! Deletions, and turning a user off, that must be refused while something
//! still refers to the entity.

use crate::{entity::EntityKey, error::StateError, model::Id, state::HomelabState};

fn ensure_unused(entity: EntityKey, referenced_by: Vec<String>) -> Result<(), StateError> {
    if referenced_by.is_empty() {
        Ok(())
    } else {
        Err(StateError::InUse {
            entity,
            referenced_by,
        })
    }
}

/// Refused while any user is a member or any project environment allows it.
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing what refers to it.
pub fn delete_group(state: &mut HomelabState, group: &Id) -> Result<(), StateError> {
    let entity = EntityKey::Group(group.clone());
    if !state.access.groups.contains_key(group) {
        return Err(StateError::NotFound(entity));
    }
    let users = state
        .access
        .users
        .iter()
        .filter(|(_, user)| {
            user.groups.contains(group) || user.shared_nas_access.contains_key(group)
        })
        .map(|(id, _)| format!("user:{id}"));
    let projects = projects_where(state, |project| {
        project
            .configured_environments()
            .iter()
            .any(|env| env.exposure.allowed().0.contains(group))
    });
    ensure_unused(entity, users.chain(projects).collect())?;
    state.access.groups.remove(group);
    Ok(())
}

/// Refused while the user owns a project, or is named in a project's
/// `allowed_users` or `mail_service`. Leftover settings and app entries become
/// orphans; see [`crate::orphans`].
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing what refers to it.
pub fn delete_user(state: &mut HomelabState, user: &Id) -> Result<(), StateError> {
    use crate::model::ProjectKind;

    let entity = EntityKey::User(user.clone());
    if !state.access.users.contains_key(user) {
        return Err(StateError::NotFound(entity));
    }
    let projects = projects_where(state, |project| {
        let bound = matches!(
            &project.kind,
            ProjectKind::GitApp { internal_bindings, .. }
                if internal_bindings.mail_service.as_ref() == Some(user)
        );
        project.owner == *user
            || bound
            || project
                .configured_environments()
                .iter()
                .any(|env| env.exposure.allowed().1.contains(user))
    });
    ensure_unused(entity, projects.collect())?;
    state.access.users.remove(user);
    Ok(())
}

/// Refused while the user owns a project, which would be left without anyone
/// who can sign in and look after it.
///
/// This guards the action only. A file in which a disabled user owns a project
/// is valid: `docs/SCHEMAS.md` does not forbid it.
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing the projects.
pub fn disable_user(state: &mut HomelabState, user: &Id) -> Result<(), StateError> {
    let entity = EntityKey::User(user.clone());
    let owned = projects_where(state, |project| project.owner == *user).collect();
    let Some(found) = state.access.users.get_mut(user) else {
        return Err(StateError::NotFound(entity));
    };
    ensure_unused(entity, owned)?;
    found.enabled = false;
    Ok(())
}

/// Refused while any user still has an entry for the project in
/// `ecosystem_roles`.
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing what refers to it.
pub fn delete_project(state: &mut HomelabState, project: &Id) -> Result<(), StateError> {
    let entity = EntityKey::Project(project.clone());
    if !state.projects.projects.contains_key(project) {
        return Err(StateError::NotFound(entity));
    }
    let users = state
        .access
        .users
        .iter()
        .filter(|(_, user)| user.ecosystem_roles.contains_key(project))
        .map(|(id, _)| format!("user:{id}"));
    ensure_unused(entity, users.collect())?;
    state.projects.projects.remove(project);
    Ok(())
}

/// Refused for the default profile and while any user is on the profile.
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing what refers to it.
pub fn delete_settings_profile(state: &mut HomelabState, profile: &Id) -> Result<(), StateError> {
    let entity = EntityKey::SettingsProfile(profile.clone());
    if !state.settings.profiles.contains_key(profile) {
        return Err(StateError::NotFound(entity));
    }
    let users = state
        .settings
        .users
        .iter()
        .filter(|(_, user)| user.profile == *profile)
        .map(|(id, _)| format!("user:{id}"));
    let default = (state.settings.default_profile == *profile)
        .then(|| EntityKey::SettingsDefault.to_string());
    ensure_unused(entity, default.into_iter().chain(users).collect())?;
    state.settings.profiles.remove(profile);
    Ok(())
}

/// Refused for the default profile and while any user is on the profile.
///
/// # Errors
///
/// [`StateError::NotFound`], or [`StateError::InUse`] listing what refers to it.
pub fn delete_apps_profile(state: &mut HomelabState, profile: &Id) -> Result<(), StateError> {
    let entity = EntityKey::AppsProfile(profile.clone());
    if !state.apps.profiles.contains_key(profile) {
        return Err(StateError::NotFound(entity));
    }
    let users = state
        .apps
        .users
        .iter()
        .filter(|(_, user)| user.profile == *profile)
        .map(|(id, _)| format!("user:{id}"));
    let default =
        (state.apps.default_profile == *profile).then(|| EntityKey::AppsDefault.to_string());
    ensure_unused(entity, default.into_iter().chain(users).collect())?;
    state.apps.profiles.remove(profile);
    Ok(())
}

fn projects_where<'a>(
    state: &'a HomelabState,
    refers: impl Fn(&crate::model::Project) -> bool + 'a,
) -> impl Iterator<Item = String> + 'a {
    state
        .projects
        .projects
        .iter()
        .filter(move |(_, project)| refers(project))
        .map(|(id, _)| format!("project:{id}"))
}
