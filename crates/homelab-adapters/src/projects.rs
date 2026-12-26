//! Repository mirroring and `WordPress` staging/production jobs.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use homelab_state_core::model::{Id, RepoConfig};
use serde::Serialize;

use crate::{
    AdapterError, now,
    progress::{ProgressStream, staged},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WordPressJob {
    CopyProductionToStaging,
    /// Takes a snapshot of production first.
    PromoteStagingToProduction,
    RollbackProduction {
        snapshot_id: String,
    },
}

/// A copy of production taken before a promotion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Snapshot {
    pub id: String,
    /// Unix seconds.
    pub created_at: i64,
}

#[async_trait]
pub trait ProjectProvisionerAdapter: Send + Sync {
    /// Makes the Forgejo and GitHub repositories match `repo`.
    async fn sync_mirror(
        &self,
        project: &Id,
        repo: &RepoConfig,
    ) -> Result<ProgressStream, AdapterError>;

    async fn run_wordpress_job(
        &self,
        project: &Id,
        job: WordPressJob,
    ) -> Result<ProgressStream, AdapterError>;

    /// Snapshots available for rollback, newest first.
    async fn list_snapshots(&self, project: &Id) -> Result<Vec<Snapshot>, AdapterError>;
}

type Snapshots = BTreeMap<Id, Vec<Snapshot>>;

/// Remembers the snapshots that promotions would take; does nothing else.
pub struct MockProjectProvisioner {
    duration: Duration,
    snapshots: Arc<Mutex<Snapshots>>,
}

impl Default for MockProjectProvisioner {
    fn default() -> Self {
        Self::with_duration(Duration::from_secs(3))
    }
}

impl MockProjectProvisioner {
    #[must_use]
    pub fn with_duration(duration: Duration) -> Self {
        Self {
            duration,
            snapshots: Arc::default(),
        }
    }
}

#[async_trait]
impl ProjectProvisionerAdapter for MockProjectProvisioner {
    async fn sync_mirror(
        &self,
        _project: &Id,
        repo: &RepoConfig,
    ) -> Result<ProgressStream, AdapterError> {
        let stages: &[&str] = match repo {
            RepoConfig::ForgejoPrimary {
                github_push_mirror: None,
                ..
            } => &["Checking the Forgejo repository"],
            RepoConfig::ForgejoPrimary { .. } => &[
                "Checking the Forgejo repository",
                "Pushing branches to GitHub",
            ],
            RepoConfig::GithubPrimary { .. } => &[
                "Checking the GitHub repository",
                "Pulling branches into Forgejo",
            ],
        };
        Ok(staged(
            stages,
            "Repositories are in sync",
            self.duration,
            || {},
        ))
    }

    async fn run_wordpress_job(
        &self,
        project: &Id,
        job: WordPressJob,
    ) -> Result<ProgressStream, AdapterError> {
        Ok(match job {
            WordPressJob::CopyProductionToStaging => staged(
                &["Copying files", "Copying the database", "Updating links"],
                "Staging now matches production",
                self.duration,
                || {},
            ),
            WordPressJob::PromoteStagingToProduction => {
                // Taken up front, as in the real job, so that it exists even if
                // a later stage fails.
                let mut snapshots = self
                    .snapshots
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let list = snapshots.entry(project.clone()).or_default();
                let snapshot = Snapshot {
                    id: format!("pre-promote-{}", list.len().saturating_add(1)),
                    created_at: now(),
                };
                list.insert(0, snapshot);
                drop(snapshots);
                staged(
                    &[
                        "Saving a snapshot of production",
                        "Copying files",
                        "Copying the database",
                        "Updating links",
                    ],
                    "Production now matches staging",
                    self.duration,
                    || {},
                )
            }
            WordPressJob::RollbackProduction { snapshot_id } => {
                let snapshots = self.list_snapshots(project).await?;
                if !snapshots.iter().any(|s| s.id == snapshot_id) {
                    return Err(AdapterError::NotFound(format!("snapshot {snapshot_id}")));
                }
                staged(
                    &["Restoring files", "Restoring the database"],
                    "Production was restored",
                    self.duration,
                    || {},
                )
            }
        })
    }

    async fn list_snapshots(&self, project: &Id) -> Result<Vec<Snapshot>, AdapterError> {
        let snapshots = self
            .snapshots
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        Ok(snapshots.get(project).cloned().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::JobStatus;

    async fn finish(mut stream: ProgressStream) -> JobStatus {
        let mut last = None;
        while let Some(event) = stream.recv().await {
            last = Some(event.status);
        }
        last.unwrap()
    }

    #[tokio::test(start_paused = true)]
    async fn promotion_creates_the_snapshot_that_rollback_needs() {
        let adapter = MockProjectProvisioner::default();
        let blog = Id::new("moms-garden-blog").unwrap();
        let rollback = |id: &str| WordPressJob::RollbackProduction {
            snapshot_id: id.into(),
        };
        assert!(matches!(
            adapter
                .run_wordpress_job(&blog, rollback("pre-promote-1"))
                .await,
            Err(AdapterError::NotFound(_))
        ));

        for job in [
            WordPressJob::CopyProductionToStaging,
            WordPressJob::PromoteStagingToProduction,
            WordPressJob::PromoteStagingToProduction,
        ] {
            let stream = adapter.run_wordpress_job(&blog, job).await.unwrap();
            assert_eq!(finish(stream).await, JobStatus::Succeeded);
        }
        let snapshots = adapter.list_snapshots(&blog).await.unwrap();
        let ids: Vec<_> = snapshots.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["pre-promote-2", "pre-promote-1"]);

        let stream = adapter
            .run_wordpress_job(&blog, rollback("pre-promote-1"))
            .await
            .unwrap();
        assert_eq!(finish(stream).await, JobStatus::Succeeded);
        // Snapshots belong to one project.
        let other = Id::new("family-recipes").unwrap();
        assert_eq!(adapter.list_snapshots(&other).await.unwrap(), Vec::new());
    }

    #[tokio::test(start_paused = true)]
    async fn mirror_sync_completes() {
        let adapter = MockProjectProvisioner::default();
        let repo = RepoConfig::ForgejoPrimary {
            repo: "stefan/x".into(),
            github_push_mirror: None,
        };
        let project = Id::new("x").unwrap();
        let stream = adapter.sync_mirror(&project, &repo).await.unwrap();
        assert_eq!(finish(stream).await, JobStatus::Succeeded);
    }
}
