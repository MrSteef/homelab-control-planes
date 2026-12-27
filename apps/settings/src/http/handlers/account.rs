//! My Account: features, email inboxes and passwords.

use std::collections::BTreeMap;

use homelab_adapters::{SecretsAdapter, secrets::SecretPath};
use homelab_state_core::{
    EntityKey, StateError, StateRepo,
    model::{Id, Inbox, InboxProvider, User},
};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};
use serde::Deserialize;
use serde_json::json;
use sha_crypt::{PasswordHasher, ShaCrypt};

use super::{Deletion, ForUser, NewPassword, name, parse_id, user_options};
use crate::{
    error::{self, invalid},
    http::{Body, Current, saved},
};

pub async fn show(
    current: Current,
    secrets: Inject<dyn SecretsAdapter>,
    query: Query<ForUser>,
) -> laravel::Result<Page> {
    let requested = query.user.as_deref().map(parse_id).transpose()?;
    let (id, user) = current.subject(requested)?;
    // Only whether they exist. There is no way to read them back.
    let mut inbox_passwords = BTreeMap::new();
    for inbox in &user.inboxes {
        let path = inbox_path(&id, &inbox.id);
        let exists = secrets.exists(&path).await.map_err(error::adapter)?;
        inbox_passwords.insert(inbox.id.clone(), exists);
    }
    let chromebook = SecretPath::ChromebookPasswordHash { user: id.clone() };
    let has_chromebook_password = secrets.exists(&chromebook).await.map_err(error::adapter)?;
    Ok(inertia::render(
        "Account",
        props! {
            subject => json!({
                "id": id,
                "display_name": user.display_name,
                "email": user.email,
            }),
            features => &user.features,
            inboxes => &user.inboxes,
            inbox_passwords,
            has_chromebook_password,
            etag => current.etag(EntityKey::User(id))?,
            if current.user.is_admin() {
                users => user_options(current.state()),
            }
        },
    ))
}

fn inbox_path(user: &Id, inbox: &Id) -> SecretPath {
    SecretPath::Inbox {
        user: user.clone(),
        inbox: inbox.clone(),
    }
}

fn require_email_sync(user: &User) -> laravel::Result<()> {
    if user.features.email_sync {
        Ok(())
    } else {
        Err(laravel::abort_with(
            403,
            "Email sync is not enabled for this account.",
        ))
    }
}

fn no_such_inbox() -> StateError {
    StateError::Rejected("This inbox does not exist anymore.".into())
}

fn find<'a>(user: &'a mut User, inbox: &Id) -> Result<&'a mut Inbox, StateError> {
    user.inboxes
        .iter_mut()
        .find(|existing| existing.id == *inbox)
        .ok_or_else(no_such_inbox)
}

fn check(mut inbox: Inbox) -> laravel::Result<Inbox> {
    inbox.label = name(&inbox.label).map_err(error::state)?;
    inbox.address = inbox.address.trim().to_owned();
    let is_address = inbox
        .address
        .split_once('@')
        .is_some_and(|(local, domain)| !local.is_empty() && domain.contains('.'));
    if !is_address || inbox.address.contains(char::is_whitespace) {
        return Err(invalid("Enter a valid email address."));
    }
    if let InboxProvider::Imap {
        host,
        port,
        username,
    } = &inbox.provider
        && (host.trim().is_empty() || *port == 0 || username.trim().is_empty())
    {
        return Err(invalid("An IMAP inbox needs a server, port and username."));
    }
    Ok(inbox)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveInbox {
    etag: String,
    inbox: Inbox,
}

fn user_mut<'a>(
    state: &'a mut homelab_state_core::HomelabState,
    id: &Id,
) -> Result<&'a mut User, StateError> {
    state
        .access
        .users
        .get_mut(id)
        .ok_or_else(|| StateError::NotFound(EntityKey::User(id.clone())))
}

pub async fn add_inbox(
    current: Current,
    repo: Inject<StateRepo>,
    Params(user): Params<String>,
    Body(input): Body<SaveInbox>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&user)?;
    let user = current.may_manage(&id)?;
    require_email_sync(user)?;
    let inbox = check(input.inbox)?;
    let whose = current.describe(&id, user, "inboxes");
    let summary = format!("Change {whose}: add {}", inbox.label);
    let entity = EntityKey::User(id.clone());
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            user_mut(state, &id)?.inboxes.push(inbox);
            Ok(())
        })
        .await?;
    saved(&mutation, "Inbox added. Set its password next.")
}

pub async fn update_inbox(
    current: Current,
    repo: Inject<StateRepo>,
    Params((user, inbox)): Params<(String, String)>,
    Body(input): Body<SaveInbox>,
) -> laravel::Result<Redirect> {
    let (id, inbox) = (parse_id(&user)?, parse_id(&inbox)?);
    let user = current.may_manage(&id)?;
    require_email_sync(user)?;
    if input.inbox.id != inbox {
        // The password is stored under the ID.
        return Err(invalid("The ID of an inbox cannot be changed."));
    }
    let new = check(input.inbox)?;
    let whose = current.describe(&id, user, "inboxes");
    let summary = format!("Change {whose}: edit {}", new.label);
    let entity = EntityKey::User(id.clone());
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            *find(user_mut(state, &id)?, &inbox)? = new;
            Ok(())
        })
        .await?;
    saved(&mutation, "Inbox saved.")
}

pub async fn delete_inbox(
    current: Current,
    repo: Inject<StateRepo>,
    secrets: Inject<dyn SecretsAdapter>,
    Params((user, inbox)): Params<(String, String)>,
    Body(input): Body<Deletion>,
) -> laravel::Result<Redirect> {
    let (id, inbox) = (parse_id(&user)?, parse_id(&inbox)?);
    let user = current.may_manage(&id)?;
    let whose = current.describe(&id, user, "inboxes");
    let summary = format!("Change {whose}: remove {inbox}");
    let entity = EntityKey::User(id.clone());
    let path = inbox_path(&id, &inbox);
    let mutation = current
        .change(&repo, entity, input.etag, summary, move |state, _| {
            let user = user_mut(state, &id)?;
            find(user, &inbox)?;
            user.inboxes.retain(|existing| existing.id != inbox);
            Ok(())
        })
        .await?;
    secrets.delete(&path).await.map_err(error::adapter)?;
    saved(&mutation, "Inbox and its password removed.")
}

fn stored() -> laravel::Result<Redirect> {
    let toast = json!({ "type": "success", "message": "Password stored." });
    inertia::flash("toast", toast)?;
    Ok(Redirect::back())
}

pub async fn set_inbox_password(
    current: Current,
    secrets: Inject<dyn SecretsAdapter>,
    Params((user, inbox)): Params<(String, String)>,
    Body(input): Body<NewPassword>,
) -> laravel::Result<Redirect> {
    let (id, inbox) = (parse_id(&user)?, parse_id(&inbox)?);
    let user = current.may_manage(&id)?;
    require_email_sync(user)?;
    if !user.inboxes.iter().any(|existing| existing.id == inbox) {
        return Err(error::state(no_such_inbox()));
    }
    let password = input.check()?;
    secrets
        .put(&inbox_path(&id, &inbox), password.into())
        .await
        .map_err(error::adapter)?;
    tracing::info!(by = %current.user.user_id, user = %id, %inbox, "inbox password set");
    stored()
}

pub async fn set_chromebook_password(
    current: Current,
    secrets: Inject<dyn SecretsAdapter>,
    Params(user): Params<String>,
    Body(input): Body<NewPassword>,
) -> laravel::Result<Redirect> {
    let id = parse_id(&user)?;
    if !current.may_manage(&id)?.features.chromebook {
        return Err(laravel::abort_with(
            403,
            "The Chromebook is not enabled for this account.",
        ));
    }
    let password = input.check()?;
    if password.chars().count() < 8 {
        return Err(invalid("Use at least 8 characters."));
    }
    // Slow on purpose, so not on a thread that serves requests.
    let hash = laravel::task::spawn_blocking(move || {
        ShaCrypt::default()
            .hash_password(password.as_bytes())
            .map(|hash| hash.to_string())
    })
    .await?
    .map_err(|e| laravel::Error::msg(format!("cannot hash the password: {e}")))?;
    secrets
        .put(
            &SecretPath::ChromebookPasswordHash { user: id.clone() },
            hash.into(),
        )
        .await
        .map_err(error::adapter)?;
    tracing::info!(by = %current.user.user_id, user = %id, "Chromebook password set");
    stored()
}
