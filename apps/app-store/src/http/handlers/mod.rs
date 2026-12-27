pub mod catalog;
pub mod devices;
pub mod packages;
pub mod profiles;

use homelab_state_core::model::Id;
use serde::Serialize;

/// A user in a picker.
#[derive(Serialize)]
pub struct UserOption<'a> {
    id: &'a Id,
    display_name: &'a str,
    enabled: bool,
}

fn parse_id(value: &str) -> laravel::Result<Id> {
    Id::new(value).map_err(|_| laravel::abort(404))
}
