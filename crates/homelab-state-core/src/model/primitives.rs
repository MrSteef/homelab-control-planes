use std::{borrow::Borrow, fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// Identifiers that may not be used as a user, group or project ID.
pub const RESERVED_IDS: [&str; 8] = [
    "root", "admin", "default", "system", "shared", "users", "projects", "all",
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a valid ID (expected ^[a-z][a-z0-9-]{{0,31}}$)")]
pub struct InvalidId(pub String);

/// Lowercase ASCII slug matching `^[a-z][a-z0-9-]{0,31}$`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Id(String);

impl Id {
    /// # Errors
    ///
    /// If `value` does not match the pattern.
    pub fn new(value: impl Into<String>) -> Result<Self, InvalidId> {
        let value = value.into();
        let valid = value.len() <= 32
            && value.starts_with(|c: char| c.is_ascii_lowercase())
            && value
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(Self(value))
        } else {
            Err(InvalidId(value))
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_reserved(&self) -> bool {
        RESERVED_IDS.contains(&self.as_str())
    }
}

impl TryFrom<String> for Id {
    type Error = InvalidId;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl FromStr for Id {
    type Err = InvalidId;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl From<Id> for String {
    fn from(id: Id) -> Self {
        id.0
    }
}

impl Borrow<str> for Id {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Id {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One canonical hostname plus any number of aliases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainSet {
    pub canonical: String,
    pub additional: Vec<String>,
}

impl DomainSet {
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.canonical.as_str()).chain(self.additional.iter().map(String::as_str))
    }

    /// Treating `self` as `domains.zones`, returns the most specific zone that
    /// `host` equals or is a subdomain of.
    #[must_use]
    pub fn zone_for(&self, host: &str) -> Option<&str> {
        self.iter()
            .filter(|zone| {
                host == *zone
                    || host
                        .strip_suffix(zone)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
            .max_by_key(|zone| zone.len())
    }
}

/// Lowercase FQDN: at least two LDH labels, and a non-numeric last label (so
/// that IPv4 addresses are not mistaken for hostnames).
#[must_use]
pub fn is_fqdn(host: &str) -> bool {
    let labels: Vec<&str> = host.split('.').collect();
    host.len() <= 253
        && labels.len() >= 2
        && labels.iter().all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
        && labels
            .last()
            .is_some_and(|tld| !tld.bytes().all(|b| b.is_ascii_digit()))
}
