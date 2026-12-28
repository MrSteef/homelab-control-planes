//! What runs for each project: repositories, environments and `WordPress`
//! staging/production jobs.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use homelab_state_core::model::{EnvironmentName, Id, Project, ProjectKind, RepoConfig};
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

/// What the provisioner knows about a project. Empty until it has done
/// something for it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ProjectStatus {
    /// When the repositories were last in sync, in Unix seconds.
    pub mirror_synced_at: Option<i64>,
    /// The enabled environments.
    pub deployments: BTreeMap<EnvironmentName, Deployment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Deployment {
    /// `None` for `WordPress`, which is not built from a commit.
    pub commit_sha: Option<String>,
    /// Unix seconds.
    pub deployed_at: i64,
}

#[async_trait]
pub trait ProjectProvisionerAdapter: Send + Sync {
    /// Makes the repositories and environments on the server match `project`,
    /// after it was added or changed. Safe to repeat.
    async fn provision(&self, id: &Id, project: &Project) -> Result<ProgressStream, AdapterError>;

    async fn status(&self, project: &Id) -> Result<ProjectStatus, AdapterError>;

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
type Statuses = BTreeMap<Id, ProjectStatus>;

/// Remembers the snapshots that promotions would take, and makes up a status;
/// does nothing else.
pub struct MockProjectProvisioner {
    duration: Duration,
    snapshots: Arc<Mutex<Snapshots>>,
    statuses: Arc<Mutex<Statuses>>,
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
            statuses: Arc::default(),
        }
    }

    /// Changes the status of `project` once a job is done.
    fn on_success(
        &self,
        project: &Id,
        change: impl FnOnce(&mut ProjectStatus) + Send + 'static,
    ) -> impl FnOnce() + Send + 'static {
        let statuses = Arc::clone(&self.statuses);
        let project = project.clone();
        move || {
            let mut statuses = statuses.lock().unwrap_or_else(PoisonError::into_inner);
            change(statuses.entry(project).or_default());
        }
    }
}

#[async_trait]
impl ProjectProvisionerAdapter for MockProjectProvisioner {
    async fn provision(&self, id: &Id, project: &Project) -> Result<ProgressStream, AdapterError> {
        let is_git = matches!(project.kind, ProjectKind::GitApp { .. });
        let enabled: Vec<_> = project
            .configured_environments()
            .iter()
            .filter(|environment| environment.enabled)
            .map(|environment| environment.name)
            .collect();
        let stages: &[&str] = if is_git {
            &["Preparing the repositories", "Updating the environments"]
        } else {
            &["Updating the websites"]
        };
        let done = self.on_success(id, move |status| {
            let now = now();
            if is_git {
                status.mirror_synced_at = Some(now);
            }
            let deployment = Deployment {
                // Made up, but it looks like one.
                commit_sha: is_git.then(|| format!("{now:040x}")),
                deployed_at: now,
            };
            status.deployments = enabled
                .into_iter()
                .map(|name| (name, deployment.clone()))
                .collect();
        });
        Ok(staged(
            stages,
            "The project is up to date",
            self.duration,
            done,
        ))
    }

    async fn status(&self, project: &Id) -> Result<ProjectStatus, AdapterError> {
        let statuses = self.statuses.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(statuses.get(project).cloned().unwrap_or_default())
    }

    async fn sync_mirror(
        &self,
        project: &Id,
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
            self.on_success(project, |status| status.mirror_synced_at = Some(now())),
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
        let status = adapter.status(&project).await.unwrap();
        assert!(status.mirror_synced_at.is_some());
        assert!(status.deployments.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn provisioning_deploys_the_enabled_environments() {
        let adapter = MockProjectProvisioner::default();
        let id = Id::new("x").unwrap();
        let mut json = serde_json::json!({
            "display_name": "X",
            "description": "",
            "owner": "stefan",
            "kind": "wordpress",
            "php_version": "8.3",
            "protect_wp_admin": true,
            "staging": { "state": "initial" },
            "production": {
                "state": "enabled",
                "domains": { "canonical": "x.family.com", "additional": [] },
                "exposure": { "type": "cloudflare_public" },
            },
        });
        let project: Project = serde_json::from_value(json.clone()).unwrap();
        let stream = adapter.provision(&id, &project).await.unwrap();
        // Only once it is done.
        assert_eq!(adapter.status(&id).await.unwrap(), ProjectStatus::default());
        assert_eq!(finish(stream).await, JobStatus::Succeeded);
        let status = adapter.status(&id).await.unwrap();
        let deployed: Vec<_> = status.deployments.keys().copied().collect();
        assert_eq!(deployed, [EnvironmentName::Production]);
        assert_eq!(status.mirror_synced_at, None);

        json["production"]["state"] = "disabled".into();
        let project: Project = serde_json::from_value(json).unwrap();
        finish(adapter.provision(&id, &project).await.unwrap()).await;
        assert_eq!(adapter.status(&id).await.unwrap(), ProjectStatus::default());
    }
}
