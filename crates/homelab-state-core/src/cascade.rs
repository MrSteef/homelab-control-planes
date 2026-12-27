//! Named-profile resolution, deviation from the profile, and the 3-mode
//! cascade for `settings.json` and `apps.json`.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    entity::{EntityKey, TargetEntity},
    error::StateError,
    model::{
        AccessFile, AppsFile, AppsUser, Id, PackageName, PackageSet, SettingKey, SettingValue,
        SettingsFile, SettingsOverrides, SettingsUser, SettingsValues,
    },
};

/// How a profile edit reaches the users on that profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CascadeMode {
    /// Existing users keep what they have; only future users see the change.
    ProfileOnly,
    /// Users without an override follow the change.
    SyncBase,
    /// Every user follows the change; overrides of it are dropped.
    ForceSync,
}

/// The `Target-Entity` trailers a cascade must be committed with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadeOutcome {
    pub targets: BTreeSet<TargetEntity>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviationStatus {
    InSync,
    /// No override, but the profile moved on since the user's base was set.
    OutdatedDefault,
    /// The user chose this explicitly, even if it now equals the profile.
    UserOverride,
}

/// Enabled users without an entry, who therefore follow the default profile.
fn implicit_users<'a, T>(
    access: &'a AccessFile,
    entries: &'a std::collections::BTreeMap<Id, T>,
) -> impl Iterator<Item = &'a Id> {
    access
        .users
        .iter()
        .filter(|(id, user)| user.enabled && !entries.contains_key(*id))
        .map(|(id, _)| id)
}

// --- settings.json ---------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingDeviation {
    pub key: SettingKey,
    pub status: DeviationStatus,
    pub profile_value: SettingValue,
    pub base_value: SettingValue,
    pub effective_value: SettingValue,
}

impl SettingsUser {
    #[must_use]
    pub fn effective(&self) -> SettingsValues {
        let mut values = self.base.clone();
        for key in SettingKey::ALL {
            if let Some(value) = self.overrides.get(key) {
                values.set(value);
            }
        }
        values
    }
}

impl SettingsFile {
    /// The user's entry, or the implicit one derived from the default profile.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn resolve_user(&self, user: &Id) -> Result<SettingsUser, StateError> {
        if let Some(entry) = self.users.get(user) {
            return Ok(entry.clone());
        }
        let profile = self.default_profile.clone();
        let base = self.profile_values(&profile)?.clone();
        Ok(SettingsUser {
            profile,
            base,
            overrides: SettingsOverrides::default(),
        })
    }

    /// The user's entry, created from the default profile if it was implicit.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn materialize_user(&mut self, user: &Id) -> Result<&mut SettingsUser, StateError> {
        let resolved = self.resolve_user(user)?;
        Ok(self.users.entry(user.clone()).or_insert(resolved))
    }

    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn deviations(&self, user: &Id) -> Result<Vec<SettingDeviation>, StateError> {
        let entry = self.resolve_user(user)?;
        let profile = self.profile_values(&entry.profile)?;
        Ok(SettingKey::ALL
            .into_iter()
            .map(|key| {
                let profile_value = profile.get(key);
                let base_value = entry.base.get(key);
                let overridden = entry.overrides.get(key);
                let status = if overridden.is_some() {
                    DeviationStatus::UserOverride
                } else if base_value == profile_value {
                    DeviationStatus::InSync
                } else {
                    DeviationStatus::OutdatedDefault
                };
                SettingDeviation {
                    key,
                    status,
                    profile_value,
                    effective_value: overridden.unwrap_or_else(|| base_value.clone()),
                    base_value,
                }
            })
            .collect())
    }

    /// Changes one value of `profile` and cascades it.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist. Nothing has changed then.
    pub fn cascade(
        &mut self,
        access: &AccessFile,
        profile: &Id,
        value: SettingValue,
        mode: CascadeMode,
    ) -> Result<CascadeOutcome, StateError> {
        let key = value.key();
        let unchanged = self.profile_values(profile)?.get(key) == value;
        let is_default = *profile == self.default_profile;
        let implicit: Vec<Id> = if is_default {
            implicit_users(access, &self.users).cloned().collect()
        } else {
            Vec::new()
        };
        let mut targets = BTreeSet::from([EntityKey::SettingsProfile(profile.clone()).into()]);

        if mode == CascadeMode::ProfileOnly {
            if unchanged {
                return Ok(CascadeOutcome { targets });
            }
            // Must happen before the profile changes: this pins the old values.
            for user in &implicit {
                self.materialize_user(user)?;
            }
        } else {
            // Implicit users have no entry to update, but they do follow the
            // new value, so their activity log should show it.
            targets.extend(implicit.iter().map(TargetEntity::user));
            for (id, user) in &mut self.users {
                if user.profile != *profile {
                    continue;
                }
                user.base.set(value.clone());
                if mode == CascadeMode::ForceSync {
                    user.overrides.clear(key);
                }
                targets.insert(TargetEntity::user(id));
            }
        }

        if let Some(entry) = self.profiles.get_mut(profile) {
            entry.values.set(value);
        }
        Ok(CascadeOutcome { targets })
    }

    fn profile_values(&self, profile: &Id) -> Result<&SettingsValues, StateError> {
        self.profiles
            .get(profile)
            .map(|entry| &entry.values)
            .ok_or_else(|| StateError::NotFound(EntityKey::SettingsProfile(profile.clone())))
    }
}

// --- apps.json -------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageChange {
    Add(PackageName),
    Remove(PackageName),
}

impl PackageChange {
    #[must_use]
    pub const fn package(&self) -> &PackageName {
        match self {
            Self::Add(package) | Self::Remove(package) => package,
        }
    }

    fn apply(&self, packages: &mut PackageSet) -> bool {
        match self {
            Self::Add(package) => packages.insert(package.clone()),
            Self::Remove(package) => packages.remove(package),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PackageDeviation {
    pub package: PackageName,
    pub status: DeviationStatus,
    pub in_profile: bool,
    pub installed: bool,
}

impl AppsUser {
    pub fn install(&mut self, package: &PackageName) {
        self.remove.remove(package);
        if !self.base_packages.contains(package) {
            self.add.insert(package.clone());
        }
    }

    pub fn uninstall(&mut self, package: &PackageName) {
        self.add.remove(package);
        if self.base_packages.contains(package) {
            self.remove.insert(package.clone());
        }
    }

    /// Follows the profile again for this package.
    pub fn reset(&mut self, package: &PackageName) {
        self.add.remove(package);
        self.remove.remove(package);
    }

    /// Starts from another set of packages. The user's own choices stay as far
    /// as they still make a difference.
    pub fn rebase(&mut self, base_packages: PackageSet) {
        self.base_packages = base_packages;
        self.normalize();
    }

    /// `(base_packages ∪ add) \ remove`
    #[must_use]
    pub fn effective(&self) -> PackageSet {
        self.base_packages
            .union(&self.add)
            .filter(|package| !self.remove.contains(*package))
            .cloned()
            .collect()
    }

    /// Restores the disjointness rules after `base_packages` changed.
    fn normalize(&mut self) {
        let base = &self.base_packages;
        self.add.retain(|package| !base.contains(package));
        self.remove.retain(|package| base.contains(package));
    }
}

impl AppsFile {
    /// The user's entry, or the implicit one derived from the default profile.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn resolve_user(&self, user: &Id) -> Result<AppsUser, StateError> {
        if let Some(entry) = self.users.get(user) {
            return Ok(entry.clone());
        }
        let profile = self.default_profile.clone();
        let base_packages = self.profile_packages(&profile)?.clone();
        Ok(AppsUser {
            profile,
            base_packages,
            add: PackageSet::default(),
            remove: PackageSet::default(),
        })
    }

    /// The user's entry, created from the default profile if it was implicit.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn materialize_user(&mut self, user: &Id) -> Result<&mut AppsUser, StateError> {
        let resolved = self.resolve_user(user)?;
        Ok(self.users.entry(user.clone()).or_insert(resolved))
    }

    /// Every package known to the profile or the user, sorted by name.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist.
    pub fn deviations(&self, user: &Id) -> Result<Vec<PackageDeviation>, StateError> {
        let entry = self.resolve_user(user)?;
        let profile = self.profile_packages(&entry.profile)?;
        let effective = entry.effective();
        let mut all: BTreeSet<&PackageName> = profile.iter().collect();
        all.extend(entry.base_packages.iter());
        all.extend(entry.add.iter());
        Ok(all
            .into_iter()
            .map(|package| {
                let in_profile = profile.contains(package);
                let overridden = entry.add.contains(package) || entry.remove.contains(package);
                let status = if overridden {
                    DeviationStatus::UserOverride
                } else if in_profile == entry.base_packages.contains(package) {
                    DeviationStatus::InSync
                } else {
                    DeviationStatus::OutdatedDefault
                };
                PackageDeviation {
                    package: package.clone(),
                    status,
                    in_profile,
                    installed: effective.contains(package),
                }
            })
            .collect())
    }

    /// Adds or removes one package of `profile` and cascades it.
    ///
    /// # Errors
    ///
    /// [`StateError::NotFound`] if the profile does not exist. Nothing has changed then.
    pub fn cascade(
        &mut self,
        access: &AccessFile,
        profile: &Id,
        change: &PackageChange,
        mode: CascadeMode,
    ) -> Result<CascadeOutcome, StateError> {
        let mut packages = self.profile_packages(profile)?.clone();
        let changed = change.apply(&mut packages);
        let implicit: Vec<Id> = if *profile == self.default_profile {
            implicit_users(access, &self.users).cloned().collect()
        } else {
            Vec::new()
        };
        let mut targets = BTreeSet::from([EntityKey::AppsProfile(profile.clone()).into()]);

        if mode == CascadeMode::ProfileOnly {
            if !changed {
                return Ok(CascadeOutcome { targets });
            }
            // Must happen before the profile changes: this pins the old set.
            for user in &implicit {
                self.materialize_user(user)?;
            }
        } else {
            targets.extend(implicit.iter().map(TargetEntity::user));
            for (id, user) in &mut self.users {
                if user.profile != *profile {
                    continue;
                }
                change.apply(&mut user.base_packages);
                if mode == CascadeMode::ForceSync {
                    user.add.remove(change.package());
                    user.remove.remove(change.package());
                }
                user.normalize();
                targets.insert(TargetEntity::user(id));
            }
        }

        if let Some(entry) = self.profiles.get_mut(profile) {
            entry.packages = packages;
        }
        Ok(CascadeOutcome { targets })
    }

    fn profile_packages(&self, profile: &Id) -> Result<&PackageSet, StateError> {
        self.profiles
            .get(profile)
            .map(|entry| &entry.packages)
            .ok_or_else(|| StateError::NotFound(EntityKey::AppsProfile(profile.clone())))
    }
}
