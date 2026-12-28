//! The four real binaries, as separate processes on one state repository.
//!
//! Every app has its own tests with in-memory stand-ins for the others. These
//! are about what only shows when they all run at once: the lock between
//! processes, rules that span files of different apps, and what is left when
//! one of them is gone.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

mod concurrency;
mod configuration;
mod household;
mod integrity;
mod orphans;
mod presence;
mod processes;
mod scripts;
mod security;
