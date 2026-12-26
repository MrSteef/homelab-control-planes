//! Hardware, backup and Nix store health.

use std::sync::{Mutex, PoisonError};

use async_trait::async_trait;
use homelab_state_core::model::Maintenance;
use serde::Serialize;

use crate::{AdapterError, days, now};

const fn gib(count: u64) -> u64 {
    count.saturating_mul(1 << 30)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FleetHealth {
    pub zfs_pools: Vec<ZfsPool>,
    pub disks: Vec<DiskHealth>,
    pub vault_backup: VaultBackup,
    pub nix_store: NixStore,
    pub deployment: CominStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ZfsPool {
    pub name: String,
    pub state: ZfsState,
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub last_scrub_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ZfsState {
    Online,
    Degraded,
    Faulted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DiskHealth {
    pub device: String,
    pub model: String,
    pub smart_passed: bool,
    pub temperature_celsius: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VaultBackup {
    /// Unix seconds of the newest PGP `.zip`; `None` if there is none.
    pub latest_zip_at: Option<i64>,
    /// Whether to warn: missing, or older than `vault_zip_max_age_days`.
    pub is_overdue: bool,
}

impl VaultBackup {
    #[must_use]
    pub fn assess(latest_zip_at: Option<i64>, maintenance: &Maintenance, now: i64) -> Self {
        let max_age = days(maintenance.vault_zip_max_age_days);
        Self {
            latest_zip_at,
            is_overdue: latest_zip_at.is_none_or(|at| now.saturating_sub(at) > max_age),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NixStore {
    pub size_bytes: u64,
    pub last_gc_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CominStatus {
    pub deployed_commit_sha: Option<String>,
    pub deployed_at: Option<i64>,
    pub succeeded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GcReport {
    pub freed_bytes: u64,
}

#[async_trait]
pub trait FleetHealthAdapter: Send + Sync {
    async fn health(&self, maintenance: &Maintenance) -> Result<FleetHealth, AdapterError>;

    /// Deletes store paths older than `nix_gc_older_than_days`.
    async fn collect_garbage(&self, maintenance: &Maintenance) -> Result<GcReport, AdapterError>;
}

/// A plausible server with one overdue vault backup, so that the warning can
/// be seen in development. Garbage collection shrinks the store once.
pub struct MockFleetHealthAdapter {
    nix_store: Mutex<NixStore>,
}

impl Default for MockFleetHealthAdapter {
    fn default() -> Self {
        Self {
            nix_store: Mutex::new(NixStore {
                size_bytes: gib(84),
                last_gc_at: Some(now().saturating_sub(days(21))),
            }),
        }
    }
}

#[async_trait]
impl FleetHealthAdapter for MockFleetHealthAdapter {
    async fn health(&self, maintenance: &Maintenance) -> Result<FleetHealth, AdapterError> {
        let now = now();
        let overdue_days = maintenance.vault_zip_max_age_days.saturating_add(3);
        let disk = |device: &str, temperature| DiskHealth {
            device: device.into(),
            model: "WDC WD80EFZZ".into(),
            smart_passed: true,
            temperature_celsius: Some(temperature),
        };
        Ok(FleetHealth {
            zfs_pools: vec![ZfsPool {
                name: "tank".into(),
                state: ZfsState::Online,
                used_bytes: gib(3_400),
                total_bytes: gib(7_200),
                last_scrub_at: Some(now.saturating_sub(days(9))),
            }],
            disks: vec![disk("/dev/sda", 34), disk("/dev/sdb", 36)],
            vault_backup: VaultBackup::assess(
                Some(now.saturating_sub(days(overdue_days))),
                maintenance,
                now,
            ),
            nix_store: self
                .nix_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone(),
            deployment: CominStatus {
                deployed_commit_sha: Some("0123456789abcdef0123456789abcdef01234567".into()),
                deployed_at: Some(now.saturating_sub(2 * 60 * 60)),
                succeeded: true,
            },
        })
    }

    async fn collect_garbage(&self, _: &Maintenance) -> Result<GcReport, AdapterError> {
        const SIZE_AFTER_GC: u64 = gib(52);
        let mut store = self
            .nix_store
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let freed_bytes = store.size_bytes.saturating_sub(SIZE_AFTER_GC);
        store.size_bytes = store.size_bytes.saturating_sub(freed_bytes);
        store.last_gc_at = Some(now());
        drop(store);
        Ok(GcReport { freed_bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maintenance() -> Maintenance {
        Maintenance {
            vault_zip_max_age_days: 45,
            ai_idle_index_delay_seconds: 120,
            nix_gc_older_than_days: 30,
            presence_history_retention_days: None,
        }
    }

    #[test]
    fn vault_backup_is_overdue_after_the_configured_age() {
        let now = days(1_000);
        let overdue = |age_seconds: Option<i64>| {
            VaultBackup::assess(age_seconds.map(|age| now - age), &maintenance(), now).is_overdue
        };
        assert!(!overdue(Some(days(45))));
        assert!(overdue(Some(days(45).saturating_add(1))));
        assert!(overdue(None));
    }

    #[tokio::test]
    async fn mock_shows_a_warning_and_reacts_to_gc() {
        let adapter = MockFleetHealthAdapter::default();
        let before = adapter.health(&maintenance()).await.unwrap();
        assert!(before.vault_backup.is_overdue);
        let report = adapter.collect_garbage(&maintenance()).await.unwrap();
        let after = adapter.health(&maintenance()).await.unwrap();
        assert!(report.freed_bytes > 0);
        assert_eq!(
            after.nix_store.size_bytes,
            before.nix_store.size_bytes - report.freed_bytes
        );
        let again = adapter.collect_garbage(&maintenance()).await.unwrap();
        assert_eq!(again.freed_bytes, 0);
    }
}
