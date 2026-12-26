//! The five state files as one value.

use std::{collections::BTreeMap, fmt, fs, path::Path};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    canonical::{parse_strict, to_canonical_json},
    error::StateError,
    model::{AccessFile, AppsFile, ProjectsFile, SCHEMA_VERSION, SettingsFile, SystemFile},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StateFile {
    System,
    Access,
    Settings,
    Apps,
    Projects,
}

impl StateFile {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Access,
        Self::Settings,
        Self::Apps,
        Self::Projects,
    ];

    /// Path relative to the repository root.
    #[must_use]
    pub const fn path(self) -> &'static str {
        match self {
            Self::System => "data/system.json",
            Self::Access => "data/access.json",
            Self::Settings => "data/settings.json",
            Self::Apps => "data/apps.json",
            Self::Projects => "data/projects.json",
        }
    }
}

impl fmt::Display for StateFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.path())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct HomelabState {
    pub system: SystemFile,
    pub access: AccessFile,
    pub settings: SettingsFile,
    pub apps: AppsFile,
    pub projects: ProjectsFile,
}

impl HomelabState {
    /// Reads and strictly parses all five files below `root`, without locking
    /// and without cross-file validation.
    ///
    /// # Errors
    ///
    /// If a file cannot be read or parsed.
    pub fn load(root: &Path) -> Result<Self, StateError> {
        Ok(Self {
            system: load_file(root, StateFile::System)?,
            access: load_file(root, StateFile::Access)?,
            settings: load_file(root, StateFile::Settings)?,
            apps: load_file(root, StateFile::Apps)?,
            projects: load_file(root, StateFile::Projects)?,
        })
    }

    /// The exact bytes a writer must store for `file`.
    ///
    /// # Errors
    ///
    /// If the file cannot be represented as JSON.
    pub fn to_json(&self, file: StateFile) -> Result<String, StateError> {
        match file {
            StateFile::System => to_canonical_json(&self.system),
            StateFile::Access => to_canonical_json(&self.access),
            StateFile::Settings => to_canonical_json(&self.settings),
            StateFile::Apps => to_canonical_json(&self.apps),
            StateFile::Projects => to_canonical_json(&self.projects),
        }
        .map_err(|e| StateError::Parse {
            file,
            message: e.to_string(),
        })
    }

    /// Canonical contents of every file that differs from `before`.
    pub(crate) fn changed_files(
        &self,
        before: &Self,
    ) -> Result<BTreeMap<StateFile, String>, StateError> {
        let mut changed = BTreeMap::new();
        for file in StateFile::ALL {
            let json = self.to_json(file)?;
            if json != before.to_json(file)? {
                changed.insert(file, json);
            }
        }
        Ok(changed)
    }
}

fn load_file<T: Serialize + DeserializeOwned>(
    root: &Path,
    file: StateFile,
) -> Result<T, StateError> {
    let path = root.join(file.path());
    let json = fs::read_to_string(&path).map_err(|source| StateError::Io { path, source })?;
    parse_file(file, &json)
}

/// Parses one state file, checking `schema_version` before anything else so
/// that a future format is reported as such and not as a field error.
///
/// # Errors
///
/// [`StateError::UnsupportedSchemaVersion`] or [`StateError::Parse`].
pub fn parse_file<T: Serialize + DeserializeOwned>(
    file: StateFile,
    json: &str,
) -> Result<T, StateError> {
    let parse_error = |message: String| StateError::Parse { file, message };
    let value: Value = serde_json::from_str(json).map_err(|e| parse_error(e.to_string()))?;
    match value.get("schema_version") {
        Some(version) if version.as_u64() == Some(u64::from(SCHEMA_VERSION)) => {}
        found => {
            return Err(StateError::UnsupportedSchemaVersion {
                file,
                found: found.map_or_else(|| "missing".to_owned(), Value::to_string),
            });
        }
    }
    parse_strict(json).map_err(parse_error)
}
