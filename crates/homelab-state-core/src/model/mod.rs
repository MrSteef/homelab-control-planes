//! Rust types for the five `data/*.json` files. Field names and enum tags are
//! the contract shared with `homelab-core`; see `docs/SCHEMAS.md`.
//!
//! Optional fields are written as an explicit `null` so that Nix can read the
//! attribute unconditionally. The only exception is
//! [`SettingsOverrides`], where the contract forbids `null`.

mod access;
mod apps;
mod primitives;
mod projects;
mod settings;
mod system;

pub use access::*;
pub use apps::*;
pub use primitives::*;
pub use projects::*;
pub use settings::*;
pub use system::*;

/// The only `schema_version` this build reads or writes.
pub const SCHEMA_VERSION: u32 = 1;
