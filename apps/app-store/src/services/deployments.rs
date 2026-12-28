//! Rolls commits out to the devices, and remembers how far that is.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use homelab_adapters::{DeployAdapter, progress::ProgressEvent};
use homelab_state_core::model::Id;
use homelab_web::jobs;
use laravel::task;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct DeployStatus {
    pub commit_sha: String,
    #[serde(flatten)]
    pub progress: ProgressEvent,
}

struct Job {
    commit_sha: String,
    devices: Vec<Id>,
}

impl Job {
    fn status(&self, progress: ProgressEvent) -> DeployStatus {
        DeployStatus {
            commit_sha: self.commit_sha.clone(),
            progress,
        }
    }

    fn waiting(&self) -> DeployStatus {
        self.status(jobs::running("Waiting for the devices"))
    }
}

#[derive(Default)]
struct State {
    /// `None` until the first deploy since the start of this process.
    status: Option<DeployStatus>,
    is_running: bool,
    /// Committed while another deploy was running. Only the newest matters.
    next: Option<Job>,
}

pub struct Deployments {
    pub adapter: Arc<dyn DeployAdapter>,
    state: Mutex<State>,
}

impl Deployments {
    #[must_use]
    pub fn new(adapter: Arc<dyn DeployAdapter>) -> Self {
        Self {
            adapter,
            state: Mutex::default(),
        }
    }

    pub fn status(&self) -> Option<DeployStatus> {
        self.state().status.clone()
    }

    /// Returns the job if it can start now. Otherwise it runs after the
    /// current one.
    fn begin(&self, job: Job) -> Option<Job> {
        let mut state = self.state();
        if state.is_running {
            state.next = Some(job);
            return None;
        }
        state.is_running = true;
        state.status = Some(job.waiting());
        drop(state);
        Some(job)
    }

    /// Runs one job and returns the next.
    async fn run(&self, job: Job) -> Option<Job> {
        let started = self.adapter.deploy(&job.commit_sha, &job.devices).await;
        let result = jobs::follow(started, "The devices could not be reached.", |progress| {
            self.state().status = Some(job.status(progress));
        })
        .await;
        self.finish(&job, result)
    }

    /// Records the result, unless the next job makes it outdated already.
    fn finish(&self, job: &Job, result: ProgressEvent) -> Option<Job> {
        let mut state = self.state();
        let next = state.next.take();
        state.is_running = next.is_some();
        state.status = Some(
            next.as_ref()
                .map_or_else(|| job.status(result), Job::waiting),
        );
        next
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Rolls a commit out in the background.
///
/// # Errors
///
/// If the application is shutting down.
pub async fn start_deploy(commit_sha: String, devices: Vec<Id>) -> laravel::Result<()> {
    let deployments = laravel::resolve::<Deployments>().await?;
    let Some(job) = deployments.begin(Job {
        commit_sha,
        devices,
    }) else {
        return Ok(());
    };
    task::background(async move {
        let mut next = Some(job);
        while let Some(job) = next {
            next = deployments.run(job).await;
        }
        Ok(())
    })
}
