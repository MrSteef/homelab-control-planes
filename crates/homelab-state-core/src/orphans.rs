//! Entries in `settings.json` and `apps.json` whose user no longer exists.

use std::collections::BTreeSet;

use crate::{entity::TargetEntity, model::Id, state::HomelabState};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Orphans {
    pub settings: BTreeSet<Id>,
    pub apps: BTreeSet<Id>,
}

impl Orphans {
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.settings.is_empty() && self.apps.is_empty()
    }

    pub fn targets(&self) -> BTreeSet<TargetEntity> {
        self.settings
            .union(&self.apps)
            .map(TargetEntity::user)
            .collect()
    }
}

#[must_use]
pub fn find_orphans(state: &HomelabState) -> Orphans {
    let unknown = |id: &&Id| !state.access.users.contains_key(*id);
    Orphans {
        settings: state
            .settings
            .users
            .keys()
            .filter(unknown)
            .cloned()
            .collect(),
        apps: state.apps.users.keys().filter(unknown).cloned().collect(),
    }
}

/// Removes every orphan and returns what was removed.
pub fn prune_orphans(state: &mut HomelabState) -> Orphans {
    let orphans = find_orphans(state);
    state
        .settings
        .users
        .retain(|id, _| !orphans.settings.contains(id));
    state.apps.users.retain(|id, _| !orphans.apps.contains(id));
    orphans
}
