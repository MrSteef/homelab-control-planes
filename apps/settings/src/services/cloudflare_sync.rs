//! Brings Cloudflare up to date in the background.
//!
//! A change is committed first and synced afterwards, so that editing from the
//! LAN also works while the internet connection is down.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use homelab_adapters::{CloudflareAdapter, cloudflare::CloudflarePlan};
use homelab_state_core::StateRepo;
use laravel::task;
use serde::Serialize;

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncStatus {
    /// Syncs are only simulated.
    pub is_dry_run: bool,
    pub is_running: bool,
    /// `None` until the first sync since the start of this process.
    pub last: Option<SyncResult>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncResult {
    /// Unix seconds.
    pub finished_at: i64,
    /// Number of changes made.
    pub changes: usize,
    pub blocked: usize,
    pub error: Option<String>,
}

struct Progress {
    status: SyncStatus,
    /// The state changed after the running sync had read it.
    is_outdated: bool,
}

pub struct CloudflareSync {
    pub adapter: Arc<dyn CloudflareAdapter>,
    repo: Arc<StateRepo>,
    progress: Mutex<Progress>,
}

impl CloudflareSync {
    #[must_use]
    pub fn new(
        adapter: Arc<dyn CloudflareAdapter>,
        repo: Arc<StateRepo>,
        is_dry_run: bool,
    ) -> Self {
        let status = SyncStatus {
            is_dry_run,
            ..SyncStatus::default()
        };
        Self {
            adapter,
            repo,
            progress: Mutex::new(Progress {
                status,
                is_outdated: false,
            }),
        }
    }

    pub fn status(&self) -> SyncStatus {
        self.progress().status.clone()
    }

    /// Returns `false` if a sync is running already, which then starts over
    /// when it is done.
    fn begin(&self) -> bool {
        let mut progress = self.progress();
        progress.is_outdated = progress.status.is_running;
        progress.status.is_running = true;
        !progress.is_outdated
    }

    async fn run(&self) -> Result<CloudflarePlan, String> {
        let snapshot = self.repo.read_snapshot().await.map_err(|e| e.to_string())?;
        self.adapter
            .sync_from_state(&snapshot)
            .await
            .map_err(|e| e.to_string())
    }

    /// Records a result. Returns `false` if another sync is needed.
    fn finish(&self, result: Result<CloudflarePlan, String>) -> bool {
        if let Err(error) = &result {
            tracing::warn!("Cloudflare sync failed: {error}");
        }
        let mut progress = self.progress();
        progress.status.last = Some(SyncResult {
            finished_at: laravel::now().timestamp().as_second(),
            changes: result.as_ref().map_or(0, |plan| plan.changes.len()),
            blocked: result.as_ref().map_or(0, |plan| plan.blocked.len()),
            error: result.err(),
        });
        let is_done = !std::mem::take(&mut progress.is_outdated);
        progress.status.is_running = !is_done;
        is_done
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Starts a sync in the background.
///
/// # Errors
///
/// If the application is shutting down.
pub async fn start_sync() -> laravel::Result<()> {
    let sync = laravel::resolve::<CloudflareSync>().await?;
    if !sync.begin() {
        return Ok(());
    }
    task::background(async move {
        while !sync.finish(sync.run().await) {}
        Ok(())
    })
}
