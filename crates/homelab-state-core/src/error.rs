use std::{io, path::PathBuf};

use crate::{entity::EntityKey, state::StateFile, validate::ValidationErrors};

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("I/O error on {}: {source}", path.display())]
    Io { path: PathBuf, source: io::Error },

    #[error("{file}: {message}")]
    Parse { file: StateFile, message: String },

    #[error("{file}: unsupported schema_version ({found})")]
    UnsupportedSchemaVersion { file: StateFile, found: String },

    #[error(transparent)]
    Validation(#[from] ValidationErrors),

    /// HTTP `409`: the entity being edited changed since the form was loaded.
    #[error("{entity} was changed by someone else")]
    Conflict {
        entity: EntityKey,
        expected: String,
        actual: String,
    },

    #[error("{0} does not exist")]
    NotFound(EntityKey),

    /// A deletion guard refused; `referenced_by` lists what still points here.
    #[error("{entity} is still in use by {}", referenced_by.join(", "))]
    InUse {
        entity: EntityKey,
        referenced_by: Vec<String>,
    },

    #[error("only an active admin may do this")]
    AdminRequired,

    #[error("invalid commit metadata: {0}")]
    InvalidCommitMeta(String),

    /// For mutation closures that refuse a request for their own reasons.
    #[error("{0}")]
    Rejected(String),

    #[error("{} is not the root of a Git work tree", .0.display())]
    NotARepository(PathBuf),

    /// Someone edited tracked files by hand. Committing now would attribute
    /// those edits to the wrong person, so nothing is written.
    #[error("the state repository has uncommitted changes: {}", .0.join(", "))]
    DirtyWorkTree(Vec<String>),

    #[error("git {command} failed: {stderr}")]
    Git { command: String, stderr: String },

    #[error("{0:?} is not a commit on the current branch")]
    UnknownCommit(String),

    /// The revert did not apply cleanly and was aborted.
    #[error("reverting {sha} conflicts with later changes in {}", files.join(", "))]
    RevertConflict {
        sha: String,
        files: Vec<String>,
        message: String,
    },

    /// The revert applied, but the result was not a valid state, so it was
    /// aborted.
    #[error("reverting {sha} would leave an invalid state: {source}")]
    RevertInvalid {
        sha: String,
        source: Box<StateError>,
    },

    #[error("reverting {sha} changes nothing")]
    RevertEmpty { sha: String },

    #[error("internal task failed: {0}")]
    Task(String),
}
