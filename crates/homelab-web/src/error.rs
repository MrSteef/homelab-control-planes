//! HTTP statuses for the errors of the shared crates.

use homelab_adapters::AdapterError;
use homelab_state_core::StateError;
use laravel::{
    Error,
    errors::{Errors, public_message},
    prelude::*,
};
use serde_json::json;

const fn state_status(error: &StateError) -> StatusCode {
    match error {
        StateError::Conflict { .. }
        | StateError::RevertConflict { .. }
        | StateError::DirtyWorkTree(_) => StatusCode::CONFLICT,
        StateError::Validation(_)
        | StateError::InUse { .. }
        | StateError::InvalidCommitMeta(_)
        | StateError::Rejected(_)
        | StateError::RevertInvalid { .. }
        | StateError::RevertEmpty { .. } => StatusCode::UNPROCESSABLE_ENTITY,
        StateError::NotFound(_) | StateError::UnknownCommit(_) => StatusCode::NOT_FOUND,
        StateError::AdminRequired => StatusCode::FORBIDDEN,
        StateError::Io { .. }
        | StateError::Parse { .. }
        | StateError::UnsupportedSchemaVersion { .. }
        | StateError::NotARepository(_)
        | StateError::Git { .. }
        | StateError::Task(_) => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// The answer to a request that the state repository refused.
pub fn state(error: StateError) -> Error {
    Error::new(state_status(&error), error)
}

/// For what only admins do: they may read what an external system said.
pub fn adapter(error: AdapterError) -> Error {
    match error {
        AdapterError::NotFound(_) => Error::new(StatusCode::NOT_FOUND, error),
        AdapterError::InvalidRequest(_) => Error::new(StatusCode::UNPROCESSABLE_ENTITY, error),
        AdapterError::External { .. } => {
            tracing::warn!("{error}");
            laravel::abort_with(StatusCode::BAD_GATEWAY, error.to_string())
        }
        AdapterError::Io(_) => Error::new(StatusCode::INTERNAL_SERVER_ERROR, error),
    }
}

/// For what everybody can do: the details only go to the log.
pub fn adapter_unavailable(error: &AdapterError, message: &'static str) -> Error {
    tracing::warn!("{error}");
    let status = match error {
        AdapterError::NotFound(_) => StatusCode::NOT_FOUND,
        AdapterError::InvalidRequest(_) => StatusCode::UNPROCESSABLE_ENTITY,
        AdapterError::External { .. } | AdapterError::Io(_) => StatusCode::BAD_GATEWAY,
    };
    laravel::abort_with(status, message)
}

/// A request that makes no sense, with a message for the user.
pub fn invalid(message: impl Into<String>) -> Error {
    state(StateError::Rejected(message.into()))
}

/// Failed changes are answered with JSON, never with a redirect. The page stays
/// as it is, so nothing that was typed is lost, and no form input ever ends up
/// in the session.
pub fn register(errors: &mut Errors) {
    errors.respond(|response, error, request| {
        let is_change = request.header("x-inertia").is_some() && request.method() != "GET";
        if !is_change && !request.wants_json() {
            return response;
        }
        let details = match error.downcast_ref::<StateError>() {
            Some(StateError::Validation(errors)) => {
                errors.0.iter().map(ToString::to_string).collect()
            }
            _ => Vec::new(),
        };
        let is_conflict = matches!(
            error.downcast_ref::<StateError>(),
            Some(StateError::Conflict { .. })
        );
        let message = if details.is_empty() {
            public_message(error)
        } else {
            "This would make the configuration invalid.".to_owned()
        };
        let body = json!({
            "message": message,
            "details": details,
            // Someone else saved first; the page is out of date.
            "is_conflict": is_conflict,
        });
        // A new response, because Inertia still turns the original into a page.
        (response.status(), Json(body)).into_response()
    });
}
