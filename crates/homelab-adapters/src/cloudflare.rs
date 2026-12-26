//! Keeps Cloudflare Access and DNS in line with the state repository.
//!
//! [`DesiredState`] and [`plan`] are pure, so the dry-run adapter here and the
//! live adapter of Milestone 2 make identical decisions. Tunnel ingress rules
//! are not covered: NixOS owns those.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{PoisonError, RwLock},
};

use async_trait::async_trait;
use homelab_state_core::{
    StateSnapshot,
    model::{AccessFile, CoreService, Exposure, Id, ProjectKind, SystemFile, User},
};
use serde::Serialize;

use crate::{AdapterError, days, now};

#[async_trait]
pub trait CloudflareAdapter: Send + Sync {
    /// What [`CloudflareAdapter::sync_from_state`] would change.
    async fn preview(&self, snapshot: &StateSnapshot) -> Result<CloudflarePlan, AdapterError>;

    /// Makes Cloudflare match `snapshot` and returns what was changed. Safe to
    /// repeat.
    async fn sync_from_state(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<CloudflarePlan, AdapterError>;

    /// Seats that [`CloudflareAdapter::reclaim_seats`] would revoke.
    async fn preview_seat_reclamation(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError>;

    async fn reclaim_seats(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError>;
}

// --- desired state ----------------------------------------------------------

/// What an Access application protects: a host, or one path pattern on it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
pub struct AccessTarget {
    pub hostname: String,
    pub path: Option<String>,
}

impl fmt::Display for AccessTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hostname)?;
        f.write_str(self.path.as_deref().unwrap_or(""))
    }
}

/// An Access application and the policy attached to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccessApp {
    pub name: String,
    pub allowed_emails: BTreeSet<String>,
}

/// Everything Cloudflare should have for one state snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredState {
    pub access_apps: BTreeMap<AccessTarget, AccessApp>,
    /// Hostname to the zone it belongs to.
    pub hostnames: BTreeMap<String, String>,
    /// `<cloudflare_tunnel_id>.cfargotunnel.com`
    pub tunnel_target: String,
}

#[must_use]
pub fn tunnel_target(system: &SystemFile) -> String {
    format!("{}.cfargotunnel.com", system.auth.cloudflare_tunnel_id)
}

/// Whether `user` may open a core service through Cloudflare. `None` for
/// services without an Access application.
fn service_policy(service: CoreService) -> Option<fn(&User) -> bool> {
    Some(match service {
        CoreService::Settings => |_| true,
        CoreService::AppStore => {
            |u| u.features.web_desktop || u.features.chromebook || u.is_active_admin()
        }
        CoreService::Ai => |u| u.features.ai_chat,
        CoreService::Nas => |u| u.features.nas,
        CoreService::Photos => |u| u.features.photos,
        CoreService::Desktop => |u| u.features.web_desktop,
        // The schema has no feature flag for it, so take the narrowest reading.
        CoreService::Code => User::is_active_admin,
        CoreService::Projects => |u| u.features.projects || u.is_active_admin(),
        // Pocket ID is what users log in *with*. Putting Access in front of it
        // would lock everyone out. The others are internal-only.
        CoreService::Identity | CoreService::Git | CoreService::Vault | CoreService::Ntfy => {
            return None;
        }
    })
}

fn emails(access: &AccessFile, allowed: impl Fn(&Id, &User) -> bool) -> BTreeSet<String> {
    access
        .users
        .iter()
        .filter(|(id, user)| user.enabled && allowed(id, user))
        .map(|(_, user)| user.email.clone())
        .collect()
}

impl DesiredState {
    #[must_use]
    pub fn from_snapshot(snapshot: &StateSnapshot) -> Self {
        let state = &snapshot.state;
        let zones = &state.system.domains.zones;
        let mut desired = Self {
            access_apps: BTreeMap::new(),
            hostnames: BTreeMap::new(),
            tunnel_target: tunnel_target(&state.system),
        };
        let expose = |hostnames: &mut BTreeMap<String, String>, host: &str| {
            // Validation guarantees a zone.
            if let Some(zone) = zones.zone_for(host) {
                hostnames.insert(host.to_owned(), zone.to_owned());
            }
        };

        for (service, domains) in &state.system.domains.services {
            if service.is_internal_only() {
                continue;
            }
            for host in domains.iter() {
                expose(&mut desired.hostnames, host);
                if let Some(allowed) = service_policy(*service) {
                    desired.access_apps.insert(
                        AccessTarget {
                            hostname: host.to_owned(),
                            path: None,
                        },
                        AccessApp {
                            name: format!("homelab: {service}"),
                            allowed_emails: emails(&state.access, |_, user| allowed(user)),
                        },
                    );
                }
            }
        }

        for (id, project) in &state.projects.projects {
            let protects_wp_admin = matches!(
                project.kind,
                ProjectKind::WordPress {
                    protect_wp_admin: true,
                    ..
                }
            );
            for env in project.configured_environments() {
                if !env.enabled || !env.exposure.is_cloudflare() {
                    continue;
                }
                let name = format!("homelab: {id} {}", env.name.as_str());
                for host in env.domains.iter() {
                    expose(&mut desired.hostnames, host);
                    if let Exposure::CloudflareProtected {
                        allowed_groups,
                        allowed_users,
                    } = env.exposure
                    {
                        desired.access_apps.insert(
                            AccessTarget {
                                hostname: host.to_owned(),
                                path: None,
                            },
                            AccessApp {
                                name: name.clone(),
                                allowed_emails: emails(&state.access, |id, user| {
                                    allowed_users.contains(id)
                                        || user.groups.iter().any(|g| allowed_groups.contains(g))
                                }),
                            },
                        );
                    }
                    if protects_wp_admin {
                        for path in ["/wp-admin*", "/wp-login.php"] {
                            desired.access_apps.insert(
                                AccessTarget {
                                    hostname: host.to_owned(),
                                    path: Some(path.to_owned()),
                                },
                                AccessApp {
                                    name: format!("{name} admin"),
                                    allowed_emails: emails(&state.access, |id, user| {
                                        *id == project.owner || user.is_active_admin()
                                    }),
                                },
                            );
                        }
                    }
                }
            }
        }
        desired
    }
}

// --- remote state and planning ----------------------------------------------

/// What Cloudflare has right now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteState {
    pub access_apps: Vec<RemoteAccessApp>,
    pub dns_records: Vec<DnsRecord>,
    pub seats: Vec<AccessSeat>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteAccessApp {
    pub target: AccessTarget,
    pub app: AccessApp,
    /// Created by this adapter. Others are never touched.
    pub managed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsRecord {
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
    pub email: String,
    /// Unix seconds; `None` if the seat was never used.
    pub last_seen_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "resource", rename_all = "snake_case")]
pub enum Change {
    AccessApp {
        action: Action,
        target: AccessTarget,
        /// The app after the change, or the one being deleted.
        app: AccessApp,
    },
    TunnelCname {
        action: Action,
        zone: String,
        hostname: String,
    },
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AccessApp { action, target, .. } => {
                write!(f, "{action:?} Access app for {target}")
            }
            Self::TunnelCname {
                action, hostname, ..
            } => write!(f, "{action:?} tunnel CNAME {hostname}"),
        }
    }
}

/// A wanted resource whose place is taken by one that this
/// adapter does not own. An admin has to resolve it by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Blocked {
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CloudflarePlan {
    pub changes: Vec<Change>,
    pub blocked: Vec<Blocked>,
}

/// The exact difference between `desired` and `remote`.
#[must_use]
pub fn plan(desired: &DesiredState, remote: &RemoteState) -> CloudflarePlan {
    let mut plan = CloudflarePlan::default();
    plan_access_apps(desired, remote, &mut plan);
    plan_dns(desired, remote, &mut plan);
    plan
}

fn plan_access_apps(desired: &DesiredState, remote: &RemoteState, plan: &mut CloudflarePlan) {
    for (target, app) in &desired.access_apps {
        let action = match remote.access_apps.iter().find(|r| r.target == *target) {
            None => Action::Create,
            Some(existing) if !existing.managed => {
                plan.blocked.push(Blocked {
                    name: target.to_string(),
                    reason: "an Access app that is not managed here already covers it".into(),
                });
                continue;
            }
            Some(existing) if existing.app == *app => continue,
            Some(_) => Action::Update,
        };
        plan.changes.push(Change::AccessApp {
            action,
            target: target.clone(),
            app: app.clone(),
        });
    }
    for existing in &remote.access_apps {
        if existing.managed && !desired.access_apps.contains_key(&existing.target) {
            plan.changes.push(Change::AccessApp {
                action: Action::Delete,
                target: existing.target.clone(),
                app: existing.app.clone(),
            });
        }
    }
}

fn plan_dns(desired: &DesiredState, remote: &RemoteState, plan: &mut CloudflarePlan) {
    let owned = |record: &DnsRecord| record.is_owned_by(&desired.tunnel_target);
    for (hostname, zone) in &desired.hostnames {
        let mut records = remote
            .dns_records
            .iter()
            .filter(|record| record.hostname == *hostname);
        let action = match records.clone().find(|record| owned(record)) {
            Some(record) if record.proxied => continue,
            Some(_) => Action::Update,
            None => match records.find(|record| record.blocks_cname()) {
                None => Action::Create,
                Some(foreign) => {
                    plan.blocked.push(Blocked {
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
        plan.changes.push(Change::TunnelCname {
            action,
            zone: zone.clone(),
            hostname: hostname.clone(),
        });
    }
    for record in remote.dns_records.iter().filter(|record| owned(record)) {
        if !desired.hostnames.contains_key(&record.hostname) {
            plan.changes.push(Change::TunnelCname {
                action: Action::Delete,
                zone: record.zone.clone(),
                hostname: record.hostname.clone(),
            });
        }
    }
}

// --- seats -------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SeatRevocation {
    pub email: String,
    pub reason: SeatRevocationReason,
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
    let enabled = emails(&state.access, |_, _| true);
    let max_idle = days(state.system.auth.inactive_seat_reclaim_days);
    seats
        .iter()
        .filter_map(|seat| {
            let reason = if !enabled.contains(&seat.email.to_lowercase()) {
                SeatRevocationReason::NoEnabledUser
            } else if seat
                .last_seen_at
                .is_some_and(|at| now.saturating_sub(at) >= max_idle)
            {
                SeatRevocationReason::Inactive
            } else {
                return None;
            };
            Some(SeatRevocation {
                email: seat.email.clone(),
                reason,
            })
        })
        .collect()
}

// --- dry run -------------------------------------------------------------------

/// Computes and logs what would change against a simulated account, without any
/// HTTP request. The simulated account is never modified.
#[derive(Debug, Default)]
pub struct DryRunCloudflareAdapter {
    remote: RwLock<RemoteState>,
}

impl DryRunCloudflareAdapter {
    /// Starts from the given account instead of an empty one.
    #[must_use]
    pub const fn with_remote(remote: RemoteState) -> Self {
        Self {
            remote: RwLock::new(remote),
        }
    }

    pub fn set_remote(&self, remote: RemoteState) {
        *self.remote.write().unwrap_or_else(PoisonError::into_inner) = remote;
    }

    fn remote(&self) -> RemoteState {
        self.remote
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl CloudflareAdapter for DryRunCloudflareAdapter {
    async fn preview(&self, snapshot: &StateSnapshot) -> Result<CloudflarePlan, AdapterError> {
        Ok(plan(&DesiredState::from_snapshot(snapshot), &self.remote()))
    }

    async fn sync_from_state(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<CloudflarePlan, AdapterError> {
        let plan = self.preview(snapshot).await?;
        for change in &plan.changes {
            tracing::info!("dry run: {change}");
        }
        for blocked in &plan.blocked {
            tracing::warn!("dry run: {} is blocked: {}", blocked.name, blocked.reason);
        }
        Ok(plan)
    }

    async fn preview_seat_reclamation(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError> {
        Ok(plan_seat_reclamation(snapshot, &self.remote().seats, now()))
    }

    async fn reclaim_seats(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<Vec<SeatRevocation>, AdapterError> {
        let revocations = self.preview_seat_reclamation(snapshot).await?;
        for revocation in &revocations {
            tracing::info!(reason = ?revocation.reason, "dry run: revoke an Access seat");
        }
        Ok(revocations)
    }
}
