use homelab_state_core::model::{AccessFile, Features, Id, UserRole};
use serde::Serialize;

use crate::AuthError;

/// The verified caller. Web apps read this from the request extensions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AuthenticatedUser {
    pub user_id: Id,
    pub email: String,
    pub display_name: String,
    pub role: UserRole,
    pub features: Features,
    pub groups: Vec<Id>,
}

impl AuthenticatedUser {
    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == UserRole::Admin
    }

    /// # Errors
    ///
    /// [`AuthError::AdminRequired`] for everyone else.
    pub fn require_admin(&self) -> Result<(), AuthError> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(AuthError::AdminRequired)
        }
    }
}

/// Finds the enabled user with this verified email address.
///
/// # Errors
///
/// [`AuthError::UnknownUser`] or [`AuthError::DisabledUser`].
pub fn resolve_user(email: &str, access: &AccessFile) -> Result<AuthenticatedUser, AuthError> {
    let email = email.trim().to_lowercase();
    let mut matches = access.users.iter().filter(|(_, user)| user.email == email);
    // Emails are unique in a valid state. If a manual edit broke that, guessing
    // which user is meant could hand out the wrong role.
    let (Some((id, user)), None) = (matches.next(), matches.next()) else {
        return Err(AuthError::UnknownUser);
    };
    if !user.enabled {
        return Err(AuthError::DisabledUser);
    }
    Ok(AuthenticatedUser {
        user_id: id.clone(),
        email,
        display_name: user.display_name.clone(),
        role: user.role,
        features: user.features.clone(),
        groups: user.groups.clone(),
    })
}
