//! Names for the things in the state repository.
//!
//! Two naming schemes exist on purpose:
//!
//! * [`EntityKey`] identifies one JSON object in one file, and is what `ETags`
//!   cover. `user:mom` (`access.json`), `settings-user:mom` and
//!   `apps-user:mom` are separate keys, so an app install never invalidates an
//!   open account form.
//! * [`TargetEntity`] is the audit name in `Target-Entity` trailers, where all
//!   three of those are simply `user:mom`.

use std::{collections::BTreeMap, fmt, str::FromStr};

use serde::{Deserialize, Serialize};

use crate::{canonical::canonical_sha256, error::StateError, model::Id, state::HomelabState};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum EntityKey {
    /// `system.json -> domains`
    SystemDomains,
    /// `system.json -> auth`
    SystemAuth,
    /// `system.json -> maintenance`
    SystemMaintenance,
    Device(Id),
    Group(Id),
    /// `access.json -> users.<id>`
    User(Id),
    /// `settings.json -> default_profile`
    SettingsDefault,
    SettingsProfile(Id),
    /// `settings.json -> users.<id>`
    SettingsUser(Id),
    /// `apps.json -> default_profile`
    AppsDefault,
    AppsProfile(Id),
    /// `apps.json -> users.<id>`
    AppsUser(Id),
    Project(Id),
}

impl fmt::Display for EntityKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SystemDomains => f.write_str("system:domains"),
            Self::SystemAuth => f.write_str("system:auth"),
            Self::SystemMaintenance => f.write_str("system:maintenance"),
            Self::Device(id) => write!(f, "device:{id}"),
            Self::Group(id) => write!(f, "group:{id}"),
            Self::User(id) => write!(f, "user:{id}"),
            Self::SettingsDefault => f.write_str("settings:default-profile"),
            Self::SettingsProfile(id) => write!(f, "settings-profile:{id}"),
            Self::SettingsUser(id) => write!(f, "settings-user:{id}"),
            Self::AppsDefault => f.write_str("apps:default-profile"),
            Self::AppsProfile(id) => write!(f, "apps-profile:{id}"),
            Self::AppsUser(id) => write!(f, "apps-user:{id}"),
            Self::Project(id) => write!(f, "project:{id}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a known entity")]
pub struct InvalidEntity(pub String);

impl FromStr for EntityKey {
    type Err = InvalidEntity;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidEntity(value.to_owned());
        let (kind, name) = value.split_once(':').ok_or_else(invalid)?;
        let id = || Id::new(name).map_err(|_| invalid());
        Ok(match (kind, name) {
            ("system", "domains") => Self::SystemDomains,
            ("system", "auth") => Self::SystemAuth,
            ("system", "maintenance") => Self::SystemMaintenance,
            ("settings", "default-profile") => Self::SettingsDefault,
            ("apps", "default-profile") => Self::AppsDefault,
            ("device", _) => Self::Device(id()?),
            ("group", _) => Self::Group(id()?),
            ("user", _) => Self::User(id()?),
            ("settings-profile", _) => Self::SettingsProfile(id()?),
            ("settings-user", _) => Self::SettingsUser(id()?),
            ("apps-profile", _) => Self::AppsProfile(id()?),
            ("apps-user", _) => Self::AppsUser(id()?),
            ("project", _) => Self::Project(id()?),
            _ => return Err(invalid()),
        })
    }
}

impl TryFrom<String> for EntityKey {
    type Error = InvalidEntity;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<EntityKey> for String {
    fn from(key: EntityKey) -> Self {
        key.to_string()
    }
}

/// The version of one entity that a form was rendered from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityEtag {
    pub entity: EntityKey,
    pub etag: String,
}

/// Audit name written as `Target-Entity: <kind>:<id>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TargetEntity(EntityKey);

impl TargetEntity {
    #[must_use]
    pub fn user(id: &Id) -> Self {
        Self(EntityKey::User(id.clone()))
    }
}

impl From<EntityKey> for TargetEntity {
    fn from(key: EntityKey) -> Self {
        Self(match key {
            EntityKey::SettingsUser(id) | EntityKey::AppsUser(id) => EntityKey::User(id),
            other => other,
        })
    }
}

impl fmt::Display for TargetEntity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// `ETag` of an entity that does not exist: the hash of JSON `null`. Passing it
/// as the expected `ETag` means "only if nobody created this in the meantime".
///
/// # Errors
///
/// Never in practice; hashing is fallible because serialization is.
pub fn absent_etag() -> Result<String, StateError> {
    etag(&())
}

fn etag<T: Serialize>(value: &T) -> Result<String, StateError> {
    canonical_sha256(value).map_err(|e| StateError::Rejected(format!("cannot hash entity: {e}")))
}

fn add_etags<T: Serialize>(
    etags: &mut BTreeMap<EntityKey, String>,
    entries: &BTreeMap<Id, T>,
    key: fn(Id) -> EntityKey,
) -> Result<(), StateError> {
    for (id, entry) in entries {
        etags.insert(key(id.clone()), etag(entry)?);
    }
    Ok(())
}

/// SHA-256 `ETags` of every entity in `state`.
///
/// # Errors
///
/// If an entity cannot be represented as JSON.
pub fn compute_etags(state: &HomelabState) -> Result<BTreeMap<EntityKey, String>, StateError> {
    let mut etags = BTreeMap::from([
        (EntityKey::SystemDomains, etag(&state.system.domains)?),
        (EntityKey::SystemAuth, etag(&state.system.auth)?),
        (
            EntityKey::SystemMaintenance,
            etag(&state.system.maintenance)?,
        ),
        (
            EntityKey::SettingsDefault,
            etag(&state.settings.default_profile)?,
        ),
        (EntityKey::AppsDefault, etag(&state.apps.default_profile)?),
    ]);
    add_etags(&mut etags, &state.system.devices, EntityKey::Device)?;
    add_etags(&mut etags, &state.access.groups, EntityKey::Group)?;
    add_etags(&mut etags, &state.access.users, EntityKey::User)?;
    add_etags(
        &mut etags,
        &state.settings.profiles,
        EntityKey::SettingsProfile,
    )?;
    add_etags(&mut etags, &state.settings.users, EntityKey::SettingsUser)?;
    add_etags(&mut etags, &state.apps.profiles, EntityKey::AppsProfile)?;
    add_etags(&mut etags, &state.apps.users, EntityKey::AppsUser)?;
    add_etags(&mut etags, &state.projects.projects, EntityKey::Project)?;
    Ok(etags)
}
