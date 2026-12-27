//! `projects.<zone>`: everybody's own apps and websites, and for admins those
//! of the whole household.

mod app;
mod http;
mod owner;
mod routes;
pub mod services;

pub use app::configure;
