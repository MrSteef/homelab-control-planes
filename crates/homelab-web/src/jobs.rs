//! Following a long-running job of an adapter.
//!
//! The process that started a job keeps its latest [`ProgressEvent`] in memory.
//! Pages ask for it every second or two while the job runs, and not at all
//! otherwise.

use homelab_adapters::{
    AdapterError,
    progress::{JobStatus, ProgressEvent, ProgressStream},
};

#[must_use]
pub fn running(message: &str) -> ProgressEvent {
    ProgressEvent {
        percent: 0,
        message: message.to_owned(),
        status: JobStatus::Running,
    }
}

fn failed(message: &str) -> ProgressEvent {
    ProgressEvent {
        percent: 100,
        message: message.to_owned(),
        status: JobStatus::Failed,
    }
}

/// Passes every intermediate step to `report`, and returns how the job ended.
/// `refused` tells the user that it could not even start.
pub async fn follow(
    started: Result<ProgressStream, AdapterError>,
    refused: &str,
    report: impl Fn(ProgressEvent) + Send,
) -> ProgressEvent {
    let mut stream = match started {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!("a job could not start: {error}");
            return failed(refused);
        }
    };
    while let Some(progress) = stream.recv().await {
        if progress.status != JobStatus::Running {
            return progress;
        }
        report(progress);
    }
    failed("It stopped halfway.")
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::sync::mpsc;

    use super::*;

    async fn play(events: &[JobStatus]) -> (Vec<JobStatus>, JobStatus) {
        let (sender, stream) = mpsc::channel(events.len().max(1));
        for status in events {
            let event = ProgressEvent {
                percent: 50,
                message: String::new(),
                status: *status,
            };
            sender.send(event).await.unwrap();
        }
        drop(sender);
        let seen = Mutex::new(Vec::new());
        let end = follow(Ok(stream), "", |event| {
            seen.lock().unwrap().push(event.status);
        })
        .await;
        (seen.into_inner().unwrap(), end.status)
    }

    #[tokio::test]
    async fn every_job_ends() {
        use JobStatus::{Failed, Running, Succeeded};

        let done = play(&[Running, Running, Succeeded]).await;
        assert_eq!(done, (vec![Running, Running], Succeeded));
        // As if the process that does the work was killed.
        assert_eq!(play(&[Running]).await, (vec![Running], Failed));
        assert_eq!(play(&[]).await, (vec![], Failed));

        let refused = Err(AdapterError::InvalidRequest("no".into()));
        let end = follow(refused, "The server is busy.", |_| {}).await;
        assert_eq!((end.status, &*end.message), (Failed, "The server is busy."));
    }
}
