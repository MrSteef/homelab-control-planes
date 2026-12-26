use std::{
    borrow::Borrow,
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::{Deref, DerefMut},
    str::FromStr,
};

use serde::{Deserialize, Serialize};

use super::Id;

/// `data/apps.json`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppsFile {
    pub schema_version: u32,
    pub default_profile: Id,
    pub profiles: BTreeMap<Id, AppsProfile>,
    pub users: BTreeMap<Id, AppsUser>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppsProfile {
    pub display_name: String,
    pub packages: PackageSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppsUser {
    pub profile: Id,
    pub base_packages: PackageSet,
    pub add: PackageSet,
    pub remove: PackageSet,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a valid Nix package attribute name")]
pub struct InvalidPackageName(pub String);

/// Nix attribute path matching `^[a-zA-Z0-9_+-]+(\.[a-zA-Z0-9_+-]+)*$`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PackageName(String);

impl PackageName {
    /// # Errors
    ///
    /// If `value` does not match the pattern.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidPackageName> {
        let value = value.into();
        let valid = value.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'+' | b'-'))
        });
        if valid {
            Ok(Self(value))
        } else {
            Err(InvalidPackageName(value))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PackageName {
    type Error = InvalidPackageName;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FromStr for PackageName {
    type Err = InvalidPackageName;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl From<PackageName> for String {
    fn from(name: PackageName) -> Self {
        name.0
    }
}

impl Borrow<str> for PackageName {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A set of packages. It always serializes sorted and deduplicated, and
/// refuses to deserialize a list that is not.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<PackageName>", into = "Vec<PackageName>")]
pub struct PackageSet(BTreeSet<PackageName>);

impl TryFrom<Vec<PackageName>> for PackageSet {
    type Error = String;
    fn try_from(names: Vec<PackageName>) -> Result<Self, Self::Error> {
        for (name, next) in names.iter().zip(names.iter().skip(1)) {
            if name >= next {
                return Err(format!(
                    "package list must be sorted and deduplicated, but {name} is followed by {next}"
                ));
            }
        }
        Ok(Self(names.into_iter().collect()))
    }
}

impl From<PackageSet> for Vec<PackageName> {
    fn from(set: PackageSet) -> Self {
        set.0.into_iter().collect()
    }
}

impl FromIterator<PackageName> for PackageSet {
    fn from_iter<I: IntoIterator<Item = PackageName>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

impl Deref for PackageSet {
    type Target = BTreeSet<PackageName>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for PackageSet {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
