//! Changes to the apps of one user. They are deltas on the newest state, so
//! they need no `ETag`.

use homelab_adapters::PackageCatalogAdapter;
use homelab_state_core::{
    EntityKey, StateError, StateRepo,
    model::{AppsUser, PackageName},
};
use homelab_web::{
    Current,
    error::{self, invalid},
    input::parse_id,
};
use laravel::prelude::*;

use crate::http::saved;

fn parse_package(value: &str) -> laravel::Result<PackageName> {
    PackageName::new(value).map_err(|e| invalid(e.to_string()))
}

/// Applies `change` to the apps of `user`. Someone who follows the default
/// profile only gets an entry of their own if something changes.
async fn change_apps(
    current: &Current,
    repo: &StateRepo,
    user: &str,
    summary: String,
    message: &str,
    change: impl FnOnce(&mut AppsUser) -> Result<(), StateError> + Send + 'static,
) -> laravel::Result<Redirect> {
    let id = parse_id(user)?;
    let whom = current.on_behalf_of(&id, current.may_manage(&id)?);
    let targets = vec![EntityKey::AppsUser(id.clone())];
    let meta = current.meta(targets, format!("{summary}{whom}"));
    let mutation = repo
        .mutate(
            None,
            move |state, _| {
                let before = state.apps.resolve_user(&id)?;
                let mut after = before.clone();
                change(&mut after)?;
                if after != before {
                    state.apps.users.insert(id, after);
                }
                Ok(())
            },
            meta,
        )
        .await
        .map_err(error::state)?;
    saved(&mutation, message).await
}

pub async fn install(
    current: Current,
    repo: Inject<StateRepo>,
    catalog: Inject<dyn PackageCatalogAdapter>,
    Params((user, package)): Params<(String, String)>,
) -> laravel::Result<Redirect> {
    let package = parse_package(&package)?;
    let may_add = current.user.is_admin() || {
        let found = catalog
            .get(&package)
            .await
            .map_err(|e| super::catalog_error(&e))?;
        found.is_some()
    };
    let summary = format!("Install {package}");
    change_apps(&current, &repo, &user, summary, "App added.", move |apps| {
        // What the profile contains can always come back.
        if !may_add && !apps.base_packages.contains(&package) {
            return Err(StateError::AdminRequired);
        }
        apps.install(&package);
        Ok(())
    })
    .await
}

pub async fn uninstall(
    current: Current,
    repo: Inject<StateRepo>,
    Params((user, package)): Params<(String, String)>,
) -> laravel::Result<Redirect> {
    let package = parse_package(&package)?;
    let summary = format!("Remove {package}");
    change_apps(
        &current,
        &repo,
        &user,
        summary,
        "App removed.",
        move |apps| {
            apps.uninstall(&package);
            Ok(())
        },
    )
    .await
}

pub async fn reset(
    current: Current,
    repo: Inject<StateRepo>,
    Params((user, package)): Params<(String, String)>,
) -> laravel::Result<Redirect> {
    let package = parse_package(&package)?;
    let summary = format!("Reset {package} to the profile default");
    let message = "Back to the default.";
    change_apps(&current, &repo, &user, summary, message, move |apps| {
        apps.reset(&package);
        Ok(())
    })
    .await
}

pub async fn reset_all(
    current: Current,
    repo: Inject<StateRepo>,
    Params(user): Params<String>,
) -> laravel::Result<Redirect> {
    let summary = "Reset all apps to the profile default".to_owned();
    let message = "All apps are back to the default.";
    change_apps(&current, &repo, &user, summary, message, |apps| {
        apps.add.clear();
        apps.remove.clear();
        Ok(())
    })
    .await
}
