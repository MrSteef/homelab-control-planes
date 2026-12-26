//! Progress of long-running jobs, streamed to the browser by the web apps.

use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProgressEvent {
    pub percent: u8,
    pub message: String,
    pub status: JobStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

/// Ends after an event whose status is not `Running`. Dropping it does not
/// cancel the job.
pub type ProgressStream = mpsc::Receiver<ProgressEvent>;

/// Plays `stages` evenly over `duration`, then runs `on_success` just before
/// the final event.
pub(crate) fn staged(
    stages: &'static [&'static str],
    done: &'static str,
    duration: Duration,
    on_success: impl FnOnce() + Send + 'static,
) -> ProgressStream {
    let count = u32::try_from(stages.len()).unwrap_or(u32::MAX).max(1);
    // Room for every event, so that a slow or absent reader never blocks.
    let (sender, receiver) = mpsc::channel(stages.len() + 1);
    tokio::spawn(async move {
        for (index, stage) in stages.iter().enumerate() {
            let percent = u8::try_from(index * 100 / stages.len()).unwrap_or(100);
            let event = ProgressEvent {
                percent,
                message: (*stage).to_owned(),
                status: JobStatus::Running,
            };
            // A closed channel only means that nobody is watching.
            let _ = sender.send(event).await;
            tokio::time::sleep(duration / count).await;
        }
        on_success();
        let event = ProgressEvent {
            percent: 100,
            message: done.to_owned(),
            status: JobStatus::Succeeded,
        };
        let _ = sender.send(event).await;
    });
    receiver
}
