pub mod catalog;
pub mod deploy;
pub mod devices;
pub mod packages;
pub mod profiles;

use homelab_adapters::AdapterError;
use homelab_web::error::adapter_unavailable;

fn catalog_error(error: &AdapterError) -> laravel::Error {
    adapter_unavailable(error, "The list of apps is not available right now.")
}
