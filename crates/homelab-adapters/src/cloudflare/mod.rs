//! Keeps Cloudflare Access and DNS in line with the state repository.
//!
//! [`DesiredState`] and [`plan`] are pure, so [`DryRunCloudflareAdapter`] and
//! [`LiveCloudflareAdapter`] make identical decisions. Tunnel ingress rules are
//! not covered: NixOS owns those.
//!
//! Access groups and apps whose name starts with [`MANAGED_PREFIX`] belong to
//! this adapter and are kept exactly as described here, whoever created them.
//! All others are left alone. DNS records are only touched under the rule in
//! [`DnsRecord::is_owned_by`].

mod desired;
mod live;
mod plan;

use std::sync::{Arc, PoisonError, RwLock};

use async_trait::async_trait;
use homelab_state_core::StateSnapshot;

pub use desired::{AccessApp, AccessRule, AccessTarget, DesiredState, MANAGED_PREFIX};
pub use live::{LiveCloudflareAdapter, LiveConfig};
pub use plan::{
    AccessSeat, Action, Blocked, Change, CloudflarePlan, DnsRecord, RemoteAccessApp,
    RemoteAccessGroup, RemoteState, Resource, SeatRevocation, SeatRevocationReason, plan,
    plan_seat_reclamation,
};

use crate::{
    AdapterError,
    config::{CloudflareSelector, SelectorError},
    now,
};

#[async_trait]
pub trait CloudflareAdapter: Send + Sync {
    /// What [`CloudflareAdapter::sync_from_state`] would change.
    async fn plan_sync(&self, snapshot: &StateSnapshot) -> Result<CloudflarePlan, AdapterError>;

    /// Makes Cloudflare match `snapshot` and returns what was changed. Safe to
    /// repeat, also after an error halfway.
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

/// The adapter chosen by `ADAPTER_CLOUDFLARE`. `live` also needs
/// `CLOUDFLARE_API_TOKEN` and `CLOUDFLARE_ACCOUNT_ID`.
///
/// # Errors
///
/// If a variable is missing or invalid, or no HTTP client can be created.
pub fn from_lookup(
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Arc<dyn CloudflareAdapter>, SelectorError> {
    Ok(match CloudflareSelector::from_lookup(&lookup)? {
        CloudflareSelector::DryRun => Arc::new(DryRunCloudflareAdapter::default()),
        CloudflareSelector::Live => {
            Arc::new(LiveCloudflareAdapter::new(LiveConfig::from_lookup(lookup)?))
        }
    })
}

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
    async fn plan_sync(&self, snapshot: &StateSnapshot) -> Result<CloudflarePlan, AdapterError> {
        Ok(plan(&DesiredState::from_snapshot(snapshot), &self.remote()))
    }

    async fn sync_from_state(
        &self,
        snapshot: &StateSnapshot,
    ) -> Result<CloudflarePlan, AdapterError> {
        let plan = self.plan_sync(snapshot).await?;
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
