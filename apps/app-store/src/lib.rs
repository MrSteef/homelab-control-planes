//! `app-store.<zone>`: everybody's own apps, and for admins the profiles that
//! they start from.

mod app;
mod config;
mod error;
mod http;
mod routes;
pub mod services;

pub use app::configure;
