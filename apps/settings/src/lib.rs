//! `settings.<zone>`: everybody's own settings, and for admins the users,
//! groups, profiles and devices of the household.

mod app;
mod config;
mod error;
mod http;
mod routes;
pub mod services;

pub use app::configure;
