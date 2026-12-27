//! What `settings`, `app-store` and `projects` have in common.
//!
//! * [`HomelabServiceProvider`]: sign-in for every request, the state
//!   repository, `apps/presence` and answers to failed changes. Every web app
//!   adds it.
//! * [`Current`]: who makes a request and the state it is based on, with `ETag`
//!   checks and the audit trail for changes.
//! * [`cloudflare`]: brings Cloudflare up to date after a change, for the apps
//!   that decide what is exposed there.
//! * [`jobs`]: follows the progress of a long-running job. Pages poll for it
//!   while it runs.

pub mod cloudflare;
mod config;
mod current;
pub mod error;
pub mod input;
pub mod jobs;
pub mod middleware;
mod provider;
#[cfg(feature = "test-support")]
pub mod testing;

pub use config::Homelab;
pub use current::{Current, announce, saved};
pub use input::Body;
pub use provider::{HomelabServiceProvider, WebApp};
