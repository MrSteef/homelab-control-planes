//! Shared core for every `homelab-control-planes` binary.
//!
//! * [`model`]: the five `data/*.json` schemas from `docs/SCHEMAS.md`.
//! * [`validate`]: single-file and cross-file invariants.
//! * [`cascade`]: profile resolution, deviation and the 3-mode cascade.
//! * [`guards`]: deletion guards. [`orphans`]: orphan detection and pruning.
//! * [`repo`]: `flock`ed snapshots, mutations and reverts with a Git audit trail.
//! * [`diff`]: what a commit changed, limited to what the viewer may see.

pub mod canonical;
pub mod cascade;
pub mod diff;
pub mod entity;
pub mod error;
pub mod git;
pub mod guards;
pub mod model;
pub mod orphans;
pub mod repo;
pub mod state;
pub mod validate;

pub use entity::{EntityEtag, EntityKey, TargetEntity};
pub use error::StateError;
pub use git::{AppInfo, CommitMeta, LogEntry, LogFilter, LogQuery, LogViewer};
pub use repo::{Mutation, PushStatus, StateRepo, StateRepoConfig, StateSnapshot};
pub use state::{HomelabState, StateFile};
pub use validate::{Rule, ValidationErrors, Violation};
