pub mod account;
pub mod activity;
pub mod cloudflare;
pub mod devices;
pub mod fleet;
pub mod groups;
pub mod profiles;
pub mod settings;
pub mod system;
pub mod users;

use homelab_state_core::{HomelabState, StateError, model::Id};
use serde::{Deserialize, Serialize};

/// A user in a picker.
#[derive(Serialize)]
pub struct UserOption<'a> {
    id: &'a Id,
    display_name: &'a str,
    enabled: bool,
}

fn user_options(state: &HomelabState) -> Vec<UserOption<'_>> {
    state
        .access
        .users
        .iter()
        .map(|(id, user)| UserOption {
            id,
            display_name: &user.display_name,
            enabled: user.enabled,
        })
        .collect()
}

#[laravel::query]
pub struct ForUser {
    /// Admins can look at somebody else's page.
    pub user: Option<String>,
}

/// The version of the entity that is being deleted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deletion {
    pub etag: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPassword {
    pub password: String,
}

impl NewPassword {
    fn check(self) -> laravel::Result<String> {
        let password = self.password;
        if password.trim().is_empty() {
            return Err(crate::error::invalid("Enter a password."));
        }
        if password.contains(['\0', '\n', '\r']) || password.len() > 1000 {
            return Err(crate::error::invalid("This password cannot be stored."));
        }
        Ok(password)
    }
}

/// Trims a name for people to read, and refuses an empty one.
fn name(value: &str) -> Result<String, StateError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 100 || value.contains(char::is_control) {
        return Err(StateError::Rejected(
            "A name needs 1 to 100 characters.".into(),
        ));
    }
    Ok(value.to_owned())
}

fn parse_id(value: &str) -> laravel::Result<Id> {
    Id::new(value).map_err(|_| laravel::abort(404))
}
