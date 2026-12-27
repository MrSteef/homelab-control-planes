//! Longer work on a project: mirrors, and moving a `WordPress` site between
//! staging and production.

use homelab_adapters::{
    ProjectProvisionerAdapter,
    projects::{Snapshot, WordPressJob},
};
use homelab_state_core::model::{Project, ProjectKind, WpEnvironment};
use homelab_web::{
    Body, Current,
    error::{adapter_unavailable, invalid},
};
use laravel::prelude::*;
use serde::Deserialize;

use super::find;
use crate::services::{self, JobsStatus, ProjectJobs, Work};

const MAX_SNAPSHOTS: usize = 10;

/// Open pages ask for this every second or two while a job runs.
pub async fn index(
    current: Current,
    jobs: Inject<ProjectJobs>,
    Params(project): Params<String>,
) -> laravel::Result<Json<JobsStatus>> {
    let (id, _) = find(&current, &project)?;
    Ok(Json(jobs.status(&id)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartJob {
    /// Only for a rollback.
    snapshot_id: Option<String>,
}

/// Returns at once; the page follows the progress.
pub async fn start(
    current: Current,
    provisioner: Inject<dyn ProjectProvisionerAdapter>,
    Params((project, job)): Params<(String, String)>,
    Body(input): Body<StartJob>,
) -> laravel::Result<Redirect> {
    let (id, project) = find(&current, &project)?;
    let work = match (job.as_str(), &project.kind) {
        ("provision", _) => Work::Provision,
        ("sync-mirror", ProjectKind::GitApp { repo, .. }) => Work::SyncMirror(repo.clone()),
        ("copy-production-to-staging", ProjectKind::WordPress { .. }) => {
            needs_both(project)?;
            Work::WordPress(WordPressJob::CopyProductionToStaging)
        }
        ("promote-staging-to-production", ProjectKind::WordPress { .. }) => {
            needs_both(project)?;
            Work::WordPress(WordPressJob::PromoteStagingToProduction)
        }
        ("rollback-production", ProjectKind::WordPress { .. }) => {
            let snapshot_id = input
                .snapshot_id
                .ok_or_else(|| invalid("Choose a snapshot."))?;
            let snapshots = provisioner.list_snapshots(&id).await;
            let snapshots = snapshots.map_err(|e| unavailable(&e))?;
            if !snapshots.iter().any(|known| known.id == snapshot_id) {
                return Err(invalid("This snapshot does not exist anymore."));
            }
            Work::WordPress(WordPressJob::RollbackProduction { snapshot_id })
        }
        _ => return Err(laravel::abort(404)),
    };
    tracing::info!(project = %id, by = %current.user.user_id, job, "job requested");
    // A second `provision` follows after the job that is running.
    let is_provision = matches!(work, Work::Provision);
    if !services::start(id, work).await? && !is_provision {
        return Err(laravel::abort_with(
            409,
            "Something else is still running for this project. Try again when it is done.",
        ));
    }
    Ok(Redirect::back())
}

fn needs_both(project: &Project) -> laravel::Result<()> {
    if let ProjectKind::WordPress {
        staging: WpEnvironment::Disabled { .. } | WpEnvironment::Enabled { .. },
        production: WpEnvironment::Disabled { .. } | WpEnvironment::Enabled { .. },
        ..
    } = project.kind
    {
        Ok(())
    } else {
        Err(invalid(
            "An admin has to set up both staging and production first.",
        ))
    }
}

/// The newest copies of production that a rollback can restore.
pub async fn snapshots(
    current: Current,
    provisioner: Inject<dyn ProjectProvisionerAdapter>,
    Params(project): Params<String>,
) -> laravel::Result<Json<Vec<Snapshot>>> {
    let (id, project) = find(&current, &project)?;
    if !matches!(project.kind, ProjectKind::WordPress { .. }) {
        return Err(laravel::abort(404));
    }
    let snapshots = provisioner.list_snapshots(&id).await;
    let mut snapshots = snapshots.map_err(|e| unavailable(&e))?;
    snapshots.truncate(MAX_SNAPSHOTS);
    Ok(Json(snapshots))
}

fn unavailable(error: &homelab_adapters::AdapterError) -> laravel::Error {
    adapter_unavailable(error, "The snapshots are not available right now.")
}
