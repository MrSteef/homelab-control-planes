//! What requests contain.

use axum::extract::{FromRequest, Request as HttpRequest};
use homelab_state_core::{HomelabState, StateError, model::Id};
use laravel::{Error, prelude::*};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::error::{self, invalid};

/// The JSON body of a request, read strictly into `T`.
pub struct Body<T>(pub T);

impl<T: DeserializeOwned> FromRequest<()> for Body<T> {
    type Rejection = Error;

    async fn from_request(request: HttpRequest, state: &()) -> laravel::Result<Self> {
        let request = Request::from_request(request, state).await?;
        let body: Value = request.json()?;
        serde_json::from_value(body)
            .map(Self)
            .map_err(|e| invalid(e.to_string()))
    }
}

/// The version of the entity that is being deleted.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deletion {
    pub etag: String,
}

/// An ID from a path. Nothing exists under an invalid one.
///
/// # Errors
///
/// `404` if it is not a valid ID.
pub fn parse_id(value: &str) -> laravel::Result<Id> {
    Id::new(value).map_err(|_| laravel::abort(404))
}

/// The ID for something new.
///
/// # Errors
///
/// `422` if it is not a valid ID.
pub fn new_id(value: String) -> laravel::Result<Id> {
    Id::new(value).map_err(|e| invalid(e.to_string()))
}

/// Trims a name for people to read, and refuses an empty one.
///
/// # Errors
///
/// `422` if it is empty, too long or contains control characters.
pub fn name(value: &str) -> laravel::Result<String> {
    checked_name(value).map_err(error::state)
}

/// Like [`name`], for use inside a mutation.
///
/// # Errors
///
/// [`StateError::Rejected`] for the same reasons.
pub fn checked_name(value: &str) -> Result<String, StateError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 100 || value.contains(char::is_control) {
        return Err(StateError::Rejected(
            "A name needs 1 to 100 characters.".into(),
        ));
    }
    Ok(value.to_owned())
}

/// A user in a picker.
#[derive(Serialize)]
pub struct UserOption<'a> {
    pub id: &'a Id,
    pub display_name: &'a str,
    pub enabled: bool,
}

#[must_use]
pub fn user_options(state: &HomelabState) -> Vec<UserOption<'_>> {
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
