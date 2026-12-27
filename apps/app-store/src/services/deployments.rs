//! Rolls commits out to the devices, and tells open pages how far that is.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use homelab_adapters::{
    DeployAdapter,
    progress::{JobStatus, ProgressEvent},
};
use homelab_state_core::model::Id;
use laravel::{
    broadcast::{Broadcast, Channel},
    event::Event,
    task,
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
pub struct DeployStatus {
    pub commit_sha: String,
    #[serde(flatten)]
    pub progress: ProgressEvent,
}

/// Replaces the `deploy` prop of every open page.
#[derive(Event)]
#[event(broadcast(immediately))]
pub struct DeployUpdated {
    status: DeployStatus,
}

impl DeployUpdated {
    /// Everyone may listen: it says nothing about who changed what.
    pub const CHANNEL: &str = "deploys";

    /// # Errors
    ///
    /// Never in practice; the name of a channel is checked at runtime.
    pub fn channel() -> laravel::Result<Channel> {
        Channel::private(Self::CHANNEL)
    }
}

impl Broadcast for DeployUpdated {
    fn broadcast_on(&self) -> laravel::Result<Vec<Channel>> {
        Ok(vec![Self::channel()?])
    }

    fn broadcast_with(&self) -> laravel::Result<Value> {
        Ok(json!({}))
    }

    fn broadcast_props(&self) -> laravel::Result<Value> {
        Ok(json!({ "deploy": self.status }))
    }
}

struct Job {
    commit_sha: String,
    devices: Vec<Id>,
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
        state.status = Some(running(&job, "Waiting for the devices"));
        drop(state);
        Some(job)
    }

    /// Runs one job and returns the next.
    async fn run(&self, job: Job) -> Option<Job> {
        let failed = |message: String| ProgressEvent {
            percent: 100,
            message,
            status: JobStatus::Failed,
        };
        let mut stream = match self.adapter.deploy(&job.commit_sha, &job.devices).await {
            Ok(stream) => stream,
            Err(error) => {
                tracing::warn!("deploy of {} failed: {error}", job.commit_sha);
                let message = "The devices could not be reached.".to_owned();
                return self.finish(&job, failed(message)).await;
            }
        };
        while let Some(progress) = stream.recv().await {
            if progress.status != JobStatus::Running {
                return self.finish(&job, progress).await;
            }
            self.publish(&job, progress).await;
        }
        let message = "The update stopped halfway.".to_owned();
        self.finish(&job, failed(message)).await
    }

    /// Announces the result, unless the next job makes it outdated already.
    async fn finish(&self, job: &Job, result: ProgressEvent) -> Option<Job> {
        let next = {
            let mut state = self.state();
            let next = state.next.take();
            state.is_running = next.is_some();
            if let Some(next) = &next {
                state.status = Some(running(next, "Waiting for the devices"));
            }
            next
        };
        if next.is_none() {
            self.publish(job, result).await;
        }
        next
    }

    async fn publish(&self, job: &Job, progress: ProgressEvent) {
        let status = DeployStatus {
            commit_sha: job.commit_sha.clone(),
            progress,
        };
        self.state().status = Some(status.clone());
        // Pages without a WebSocket connection ask for the status themselves.
        if let Err(error) = (DeployUpdated { status }).dispatch().await {
            tracing::warn!("cannot announce the progress of a deploy: {error}");
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn running(job: &Job, message: &str) -> DeployStatus {
    DeployStatus {
        commit_sha: job.commit_sha.clone(),
        progress: ProgressEvent {
            percent: 0,
            message: message.to_owned(),
            status: JobStatus::Running,
        },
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
