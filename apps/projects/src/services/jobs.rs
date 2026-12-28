//! Runs the jobs of each project one after the other, and remembers how far
//! they are.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use homelab_adapters::{
    AdapterError, ProjectProvisionerAdapter,
    progress::{ProgressEvent, ProgressStream},
    projects::WordPressJob,
};
use homelab_state_core::{
    StateRepo,
    model::{Id, RepoConfig},
};
use homelab_web::jobs::{follow, running};
use laravel::task;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    /// Brings the server in line with the saved project.
    Provision,
    SyncMirror,
    CopyProductionToStaging,
    PromoteStagingToProduction,
    RollbackProduction,
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    /// Counts up, so that a page can tell one job from the next.
    pub number: u64,
    pub kind: JobKind,
    #[serde(flatten)]
    pub progress: ProgressEvent,
}

/// What a page asks for while a job is running.
#[derive(Debug, Clone, Default, Serialize)]
pub struct JobsStatus {
    pub running: Option<Job>,
    /// The last one that ended since the start of this process.
    pub ended: Option<Job>,
}

#[derive(Debug, Clone)]
pub enum Work {
    Provision,
    SyncMirror(RepoConfig),
    WordPress(WordPressJob),
}

impl Work {
    const fn kind(&self) -> JobKind {
        match self {
            Self::Provision => JobKind::Provision,
            Self::SyncMirror(_) => JobKind::SyncMirror,
            Self::WordPress(WordPressJob::CopyProductionToStaging) => {
                JobKind::CopyProductionToStaging
            }
            Self::WordPress(WordPressJob::PromoteStagingToProduction) => {
                JobKind::PromoteStagingToProduction
            }
            Self::WordPress(WordPressJob::RollbackProduction { .. }) => JobKind::RollbackProduction,
        }
    }
}

#[derive(Default)]
struct Slot {
    status: JobsStatus,
    /// The project was changed after the running job had started.
    is_outdated: bool,
}

#[derive(Default)]
struct State {
    last_number: u64,
    slots: BTreeMap<Id, Slot>,
}

impl State {
    fn begin(&mut self, project: &Id, kind: JobKind) {
        self.last_number = self.last_number.saturating_add(1);
        let job = Job {
            number: self.last_number,
            kind,
            progress: running("Starting"),
        };
        let slot = self.slots.entry(project.clone()).or_default();
        slot.is_outdated = false;
        slot.status.running = Some(job);
    }
}

pub struct ProjectJobs {
    adapter: Arc<dyn ProjectProvisionerAdapter>,
    repo: Arc<StateRepo>,
    state: Mutex<State>,
}

impl ProjectJobs {
    #[must_use]
    pub fn new(adapter: Arc<dyn ProjectProvisionerAdapter>, repo: Arc<StateRepo>) -> Self {
        Self {
            adapter,
            repo,
            state: Mutex::default(),
        }
    }

    pub fn status(&self, project: &Id) -> JobsStatus {
        self.state()
            .slots
            .get(project)
            .map_or_else(JobsStatus::default, |slot| slot.status.clone())
    }

    /// Drops what is known about a deleted project.
    pub fn forget(&self, project: &Id) {
        self.state().slots.remove(project);
    }

    /// Returns `false` if a job is running already. A `Provision` then follows
    /// after it; anything else has to be asked for again.
    fn begin(&self, project: &Id, kind: JobKind) -> bool {
        let mut state = self.state();
        if let Some(slot) = state.slots.get_mut(project)
            && slot.status.running.is_some()
        {
            slot.is_outdated |= kind == JobKind::Provision;
            return false;
        }
        state.begin(project, kind);
        true
    }

    async fn launch(&self, project: &Id, work: Work) -> Result<ProgressStream, AdapterError> {
        match work {
            Work::Provision => {
                // Always the newest, also when this had to wait.
                let snapshot = self.repo.read_snapshot().await;
                let snapshot = snapshot.map_err(|error| AdapterError::External {
                    system: "state repository",
                    message: error.to_string(),
                })?;
                let config = snapshot.state.projects.projects.get(project);
                let config =
                    config.ok_or_else(|| AdapterError::NotFound(format!("project {project}")))?;
                self.adapter.provision(project, config).await
            }
            Work::SyncMirror(repo) => self.adapter.sync_mirror(project, &repo).await,
            Work::WordPress(job) => self.adapter.run_wordpress_job(project, job).await,
        }
    }

    fn report(&self, project: &Id, progress: ProgressEvent) {
        if let Some(slot) = self.state().slots.get_mut(project)
            && let Some(job) = &mut slot.status.running
        {
            job.progress = progress;
        }
    }

    /// Returns `true` if the project has to be provisioned once more.
    fn finish(&self, project: &Id, result: ProgressEvent) -> bool {
        let mut state = self.state();
        // Without a slot, the project was deleted in the meantime.
        let Some(slot) = state.slots.get_mut(project) else {
            return false;
        };
        if let Some(job) = slot.status.running.take() {
            slot.status.ended = Some(Job {
                progress: result,
                ..job
            });
        }
        let is_outdated = slot.is_outdated;
        if is_outdated {
            state.begin(project, JobKind::Provision);
        }
        is_outdated
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Starts a job in the background. Returns `false` if another one is running;
/// see [`ProjectJobs::begin`].
///
/// # Errors
///
/// If the application is shutting down.
pub async fn start(project: Id, work: Work) -> laravel::Result<bool> {
    let jobs = laravel::resolve::<ProjectJobs>().await?;
    if !jobs.begin(&project, work.kind()) {
        return Ok(false);
    }
    task::background(async move {
        let mut next = Some(work);
        while let Some(work) = next {
            let started = jobs.launch(&project, work).await;
            let result = follow(started, "The server did not accept this job.", |progress| {
                jobs.report(&project, progress);
            })
            .await;
            next = jobs.finish(&project, result).then_some(Work::Provision);
        }
        Ok(())
    })?;
    Ok(true)
}
