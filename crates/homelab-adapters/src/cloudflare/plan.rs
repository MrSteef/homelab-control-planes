//! The difference between what Cloudflare has and what it should have.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use homelab_state_core::StateSnapshot;
use serde::Serialize;

use super::desired::{AccessApp, AccessRule, AccessTarget, DesiredState, MANAGED_PREFIX};
use crate::days;

/// What Cloudflare has right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteState {
    pub access_groups: Vec<RemoteAccessGroup>,
    pub access_apps: Vec<RemoteAccessApp>,
    pub dns_records: Vec<DnsRecord>,
    pub seats: Vec<AccessSeat>,
    /// Configured zones that the account does not have.
    pub missing_zones: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccessGroup {
    pub id: String,
    pub name: String,
    pub members: BTreeSet<AccessRule>,
    /// Has `exclude` or `require` rules, which this adapter never writes.
    pub has_other_rules: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccessApp {
    pub id: String,
    pub name: String,
    pub destinations: BTreeSet<AccessTarget>,
    pub rules: BTreeSet<AccessRule>,
    /// Has anything but one plain allow policy.
    pub has_other_policies: bool,
    pub allowed_idps: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsRecord {
    pub id: String,
    pub hostname: String,
    pub zone: String,
    /// `CNAME`, `A`, `MX`, ...
    pub record_type: String,
    pub content: String,
    pub proxied: bool,
}

impl DnsRecord {
    /// The safety guardrail: only a `CNAME` that points at our own tunnel may
    /// ever be modified or deleted.
    #[must_use]
    pub fn is_owned_by(&self, tunnel_target: &str) -> bool {
        self.record_type == "CNAME" && self.content == tunnel_target
    }

    /// Record types that rule out a `CNAME` with the same name, or that already
    /// decide where its web traffic goes.
    fn blocks_cname(&self) -> bool {
        matches!(self.record_type.as_str(), "A" | "AAAA" | "CNAME" | "NS")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessSeat {
    pub seat_uid: String,
    pub email: String,
    /// Unix seconds; `None` if the seat was never used.
    pub last_seen_at: Option<i64>,
    /// Also uses the WARP client, which `last_seen_at` says nothing about.
    pub uses_gateway: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    AccessGroup,
    AccessApp,
    TunnelCname,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub resource: Resource,
    pub action: Action,
    /// Name of the group or app, or the hostname.
    pub name: String,
    /// Readable settings that appear, such as members or hostnames.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    /// Cloudflare's ID of the existing resource; `None` when creating.
    #[serde(skip)]
    pub remote_id: Option<String>,
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let resource = match self.resource {
            Resource::AccessGroup => "Access group",
            Resource::AccessApp => "Access app",
            Resource::TunnelCname => "tunnel CNAME",
        };
        write!(f, "{:?} {resource} {}", self.action, self.name)
    }
}

/// A wanted resource whose place is taken by one that this
/// adapter does not own. An admin has to resolve it by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blocked {
    pub name: String,
    pub reason: String,
}

/// `changes` are in the order they have to be made: protection appears before
/// a hostname does, and goes away after it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CloudflarePlan {
    pub changes: Vec<Change>,
    pub blocked: Vec<Blocked>,
}

/// The exact difference between `desired` and `remote`.
#[must_use]
pub fn plan(desired: &DesiredState, remote: &RemoteState) -> CloudflarePlan {
    let mut blocked = Vec::new();
    let mut hostnames = desired.hostnames.clone();
    hostnames.retain(|host, zone| {
        let missing = remote.missing_zones.contains(zone);
        if missing {
            blocked.push(Blocked {
                name: host.clone(),
                reason: format!("zone {zone} is not in this Cloudflare account"),
            });
        }
        !missing
    });
    let apps = available_apps(desired, remote, &mut blocked);

    let mut upserts = Vec::new();
    let mut deletes = Vec::new();
    plan_groups(desired, remote, &mut upserts, &mut deletes);
    plan_apps(desired, &apps, remote, &mut upserts, &mut deletes);
    plan_dns(
        desired,
        &hostnames,
        remote,
        &mut upserts,
        &mut deletes,
        &mut blocked,
    );
    // Groups are used by apps, and apps protect hostnames.
    deletes.reverse();
    upserts.extend(deletes);
    CloudflarePlan {
        changes: upserts,
        blocked,
    }
}

/// The wanted apps without the destinations that cannot be used. A destination
/// covered by somebody else's app is dropped on its own, so that the other
/// hostnames of the same app stay protected.
pub(super) fn available_apps(
    desired: &DesiredState,
    remote: &RemoteState,
    blocked: &mut Vec<Blocked>,
) -> BTreeMap<String, AccessApp> {
    let taken: BTreeMap<&AccessTarget, &str> = remote
        .access_apps
        .iter()
        .filter(|app| !is_managed(&app.name))
        .flat_map(|app| app.destinations.iter().map(|d| (d, app.name.as_str())))
        .collect();
    let mut apps = desired.access_apps.clone();
    apps.retain(|_, app| {
        app.destinations.retain(|destination| {
            let zone = desired.hostnames.get(&destination.hostname);
            if zone.is_none_or(|zone| remote.missing_zones.contains(zone)) {
                return false;
            }
            let Some(owner) = taken.get(destination) else {
                return true;
            };
            blocked.push(Blocked {
                name: destination.to_string(),
                reason: format!("the Access app {owner:?}, not managed here, already covers it"),
            });
            false
        });
        !app.destinations.is_empty()
    });
    apps
}

fn is_managed(name: &str) -> bool {
    name.starts_with(MANAGED_PREFIX)
}

/// Compares two sets of settings in their readable form.
fn difference<T: Ord + fmt::Display>(
    wanted: &BTreeSet<T>,
    existing: &BTreeSet<T>,
) -> (Vec<String>, Vec<String>) {
    let missing = |a: &BTreeSet<T>, b: &BTreeSet<T>| a.difference(b).map(T::to_string).collect();
    (missing(wanted, existing), missing(existing, wanted))
}

fn change(
    resource: Resource,
    name: &str,
    existing: Option<&str>,
    (added, removed): (Vec<String>, Vec<String>),
) -> Option<Change> {
    let action = match existing {
        None => Action::Create,
        Some(_) if added.is_empty() && removed.is_empty() => return None,
        Some(_) => Action::Update,
    };
    Some(Change {
        resource,
        action,
        name: name.to_owned(),
        added,
        removed,
        remote_id: existing.map(str::to_owned),
    })
}

fn deletion(resource: Resource, name: &str, id: &str, removed: Vec<String>) -> Change {
    Change {
        resource,
        action: Action::Delete,
        name: name.to_owned(),
        added: Vec::new(),
        removed,
        remote_id: Some(id.to_owned()),
    }
}

fn strings<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> Vec<String> {
    items.into_iter().map(|item| item.to_string()).collect()
}

fn plan_groups(
    desired: &DesiredState,
    remote: &RemoteState,
    upserts: &mut Vec<Change>,
    deletes: &mut Vec<Change>,
) {
    let mut kept = BTreeMap::new();
    for group in remote.access_groups.iter().filter(|g| is_managed(&g.name)) {
        // The second of two groups with the same name is a leftover.
        if desired.access_groups.contains_key(&group.name) && !kept.contains_key(&group.name) {
            kept.insert(&group.name, group);
        } else {
            deletes.push(deletion(
                Resource::AccessGroup,
                &group.name,
                &group.id,
                strings(&group.members),
            ));
        }
    }
    for (name, members) in &desired.access_groups {
        let wanted = members.iter().cloned().map(AccessRule::Email).collect();
        let existing = kept.get(name);
        let none = BTreeSet::new();
        let (added, mut removed) = difference(&wanted, existing.map_or(&none, |g| &g.members));
        if existing.is_some_and(|g| g.has_other_rules) {
            removed.push("exclude and require rules".into());
        }
        upserts.extend(change(
            Resource::AccessGroup,
            name,
            existing.map(|g| g.id.as_str()),
            (added, removed),
        ));
    }
}

fn plan_apps(
    desired: &DesiredState,
    apps: &BTreeMap<String, AccessApp>,
    remote: &RemoteState,
    upserts: &mut Vec<Change>,
    deletes: &mut Vec<Change>,
) {
    let mut kept = BTreeMap::new();
    for app in remote.access_apps.iter().filter(|a| is_managed(&a.name)) {
        if apps.contains_key(&app.name) && !kept.contains_key(&app.name) {
            kept.insert(&app.name, app);
        } else {
            deletes.push(deletion(
                Resource::AccessApp,
                &app.name,
                &app.id,
                strings(&app.destinations),
            ));
        }
    }
    for (name, app) in apps {
        let existing = kept.get(name);
        let destinations = app.destinations.iter().cloned().collect();
        let (mut added, mut removed) = difference(
            &destinations,
            existing.map_or(&BTreeSet::new(), |a| &a.destinations),
        );
        let (allowed, disallowed) =
            difference(&app.rules, existing.map_or(&BTreeSet::new(), |a| &a.rules));
        added.extend(allowed.iter().map(|rule| format!("allow {rule}")));
        removed.extend(disallowed.iter().map(|rule| format!("allow {rule}")));
        if let Some(idps) = &desired.allowed_idps {
            let (new, old) =
                difference(idps, existing.map_or(&BTreeSet::new(), |a| &a.allowed_idps));
            added.extend(new.iter().map(|id| format!("identity provider {id}")));
            removed.extend(old.iter().map(|id| format!("identity provider {id}")));
        }
        if existing.is_some_and(|a| a.has_other_policies) {
            removed.push("other policies".into());
        }
        upserts.extend(change(
            Resource::AccessApp,
            name,
            existing.map(|a| a.id.as_str()),
            (added, removed),
        ));
    }
}

fn plan_dns(
    desired: &DesiredState,
    hostnames: &BTreeMap<String, String>,
    remote: &RemoteState,
    upserts: &mut Vec<Change>,
    deletes: &mut Vec<Change>,
    blocked: &mut Vec<Blocked>,
) {
    let owned = |record: &DnsRecord| record.is_owned_by(&desired.tunnel_target);
    for hostname in hostnames.keys() {
        let mut records = remote
            .dns_records
            .iter()
            .filter(|record| record.hostname == *hostname);
        let existing = records.clone().find(|record| owned(record));
        let added = match existing {
            Some(record) if record.proxied => continue,
            Some(_) => "proxied through Cloudflare".to_owned(),
            None => match records.find(|record| record.blocks_cname()) {
                None => format!("points to {}", desired.tunnel_target),
                Some(foreign) => {
                    blocked.push(Blocked {
                        name: hostname.clone(),
                        reason: format!(
                            "an existing {} record points to {}",
                            foreign.record_type, foreign.content
                        ),
                    });
                    continue;
                }
            },
        };
        upserts.extend(change(
            Resource::TunnelCname,
            hostname,
            existing.map(|record| record.id.as_str()),
            (vec![added], Vec::new()),
        ));
    }
    for record in remote.dns_records.iter().filter(|record| owned(record)) {
        if !desired.hostnames.contains_key(&record.hostname) {
            deletes.push(deletion(
                Resource::TunnelCname,
                &record.hostname,
                &record.id,
                vec![format!("points to {}", record.content)],
            ));
        }
    }
}

// --- seats -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeatRevocation {
    pub email: String,
    pub reason: SeatRevocationReason,
    /// Unix seconds.
    pub last_seen_at: Option<i64>,
    #[serde(skip)]
    pub seat_uid: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatRevocationReason {
    /// Disabled, deleted, or never a member of the household.
    NoEnabledUser,
    /// Not used for `inactive_seat_reclaim_days`. The user gets a new seat at
    /// their next login.
    Inactive,
}

#[must_use]
pub fn plan_seat_reclamation(
    snapshot: &StateSnapshot,
    seats: &[AccessSeat],
    now: i64,
) -> Vec<SeatRevocation> {
    let state = &snapshot.state;
    let enabled: BTreeSet<&str> = state
        .access
        .users
        .values()
        .filter(|user| user.enabled)
        .map(|user| user.email.as_str())
        .collect();
    let max_idle = days(state.system.auth.inactive_seat_reclaim_days);
    let is_idle = |seat: &AccessSeat| {
        !seat.uses_gateway
            && seat
                .last_seen_at
                .is_some_and(|at| now.saturating_sub(at) >= max_idle)
    };
    seats
        .iter()
        .filter_map(|seat| {
            let reason = if !enabled.contains(seat.email.to_lowercase().as_str()) {
                SeatRevocationReason::NoEnabledUser
            } else if is_idle(seat) {
                SeatRevocationReason::Inactive
            } else {
                return None;
            };
            Some(SeatRevocation {
                email: seat.email.clone(),
                reason,
                last_seen_at: seat.last_seen_at,
                seat_uid: seat.seat_uid.clone(),
            })
        })
        .collect()
}
