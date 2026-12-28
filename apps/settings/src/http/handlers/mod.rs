pub mod account;
pub mod activity;
pub mod devices;
pub mod fleet;
pub mod groups;
pub mod profiles;
pub mod seats;
pub mod settings;
pub mod system;
pub mod users;

use homelab_web::error::invalid;
use serde::Deserialize;

#[laravel::query]
pub struct ForUser {
    /// Admins can look at somebody else's page.
    pub user: Option<String>,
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
            return Err(invalid("Enter a password."));
        }
        if password.contains(['\0', '\n', '\r']) || password.len() > 1000 {
            return Err(invalid("This password cannot be stored."));
        }
        Ok(password)
    }
}
