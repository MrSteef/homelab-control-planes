use std::{future::ready, sync::Arc};

use axum::{extract::FromRequestParts, http::request::Parts};
use homelab_auth::AuthenticatedUser;
use homelab_state_core::{
    CommitMeta, EntityEtag, EntityKey, HomelabState, Mutation, PushStatus, StateError, StateRepo,
    StateSnapshot, TargetEntity,
    model::{Id, User},
};
use laravel::{Error, inertia, prelude::*};
use serde_json::json;

use crate::{error, services::start_deploy};

/// Whether someone has a desktop or Chromebook to install apps on.
pub fn may_enter(user: &AuthenticatedUser) -> bool {
    user.features.web_desktop || user.features.chromebook || user.is_admin()
}

/// Who is making this request, and the state it is based on. Stored in the
/// request by [`authenticate`](super::middleware::authenticate).
#[derive(Clone)]
pub struct Current {
    pub user: AuthenticatedUser,
    pub snapshot: Arc<StateSnapshot>,
    pub origin_host: String,
    pub client_device: Option<String>,
    pub client_ip: String,
}

impl FromRequestParts<()> for Current {
    type Rejection = Error;

    fn from_request_parts(
        parts: &mut Parts,
        (): &(),
    ) -> impl Future<Output = laravel::Result<Self>> {
        let current = parts.extensions.get::<Self>().cloned();
        ready(current.ok_or_else(|| laravel::abort(401)))
    }
}

impl Current {
    pub fn state(&self) -> &HomelabState {
        &self.snapshot.state
    }

    /// Everyone may work on themselves; only admins on others.
    pub fn may_manage(&self, id: &Id) -> laravel::Result<&User> {
        if self.user.user_id != *id && !self.user.is_admin() {
            return Err(laravel::abort(403));
        }
        self.state()
            .access
            .users
            .get(id)
            .ok_or_else(|| error::state(StateError::NotFound(EntityKey::User(id.clone()))))
    }

    /// The user to show: `id` if given and allowed, otherwise the caller.
    pub fn subject(&self, id: Option<Id>) -> laravel::Result<(Id, &User)> {
        let id = id.unwrap_or_else(|| self.user.user_id.clone());
        let user = self.may_manage(&id)?;
        Ok((id, user))
    }

    /// `" for Mom"` for a change by an admin, and nothing for an own one.
    pub fn on_behalf_of(&self, id: &Id, user: &User) -> String {
        if self.user.user_id == *id {
            String::new()
        } else {
            format!(" for {}", user.display_name)
        }
    }

    pub fn etag(&self, entity: EntityKey) -> laravel::Result<String> {
        Ok(self.snapshot.etag(entity).map_err(error::state)?.etag)
    }

    pub fn meta(&self, targets: Vec<EntityKey>, summary: impl Into<String>) -> CommitMeta {
        let targets = targets.into_iter().map(TargetEntity::from);
        let mut meta = CommitMeta::new(self.user.user_id.clone(), targets, summary);
        meta.origin_host = Some(self.origin_host.clone());
        meta.client_device.clone_from(&self.client_device);
        meta.client_ip = Some(self.client_ip.clone());
        meta
    }

    /// Commits a change to `entity`, if it still has the version `etag` that
    /// the user was looking at.
    pub async fn change<T, F>(
        &self,
        repo: &StateRepo,
        entity: EntityKey,
        etag: String,
        summary: impl Into<String>,
        change: F,
    ) -> laravel::Result<Mutation<T>>
    where
        T: Send + 'static,
        F: FnOnce(&mut HomelabState, &mut CommitMeta) -> Result<T, StateError> + Send + 'static,
    {
        let meta = self.meta(vec![entity.clone()], summary);
        let expected = EntityEtag { entity, etag };
        repo.mutate(Some(expected), change, meta)
            .await
            .map_err(error::state)
    }
}

/// Rolls the change out and goes back to the page with a message about it.
pub async fn saved<T: Sync>(mutation: &Mutation<T>, message: &str) -> laravel::Result<Redirect> {
    if let Some(commit) = &mutation.commit {
        let devices = mutation.snapshot.state.system.devices.keys();
        start_deploy(commit.clone(), devices.cloned().collect()).await?;
    }
    let (kind, message) = match (&mutation.commit, &mutation.push) {
        (None, _) => ("info", "Nothing changed."),
        (Some(_), PushStatus::Failed(error)) => {
            tracing::warn!("git push failed: {error}");
            (
                "warning",
                "Saved on this server. Sending it to Git failed; the next change tries again.",
            )
        }
        (Some(_), PushStatus::Pushed | PushStatus::Skipped) => ("success", message),
    };
    inertia::flash("toast", json!({ "type": kind, "message": message }))?;
    Ok(Redirect::back())
}
