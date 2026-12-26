//! Rolling a commit out to the household's devices.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use homelab_state_core::model::Id;
use serde::Serialize;

use crate::{
    AdapterError,
    progress::{ProgressStream, staged},
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceSync {
    pub device_id: Id,
    /// Last commit the device is known to run.
    pub synced_commit_sha: Option<String>,
    pub status: DeviceSyncStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSyncStatus {
    /// Never reported.
    Unknown,
    Syncing,
    Synced,
    Failed,
}

#[async_trait]
pub trait DeployAdapter: Send + Sync {
    /// Starts rolling out `commit_sha` to `devices`.
    async fn deploy(
        &self,
        commit_sha: &str,
        devices: &[Id],
    ) -> Result<ProgressStream, AdapterError>;

    /// State of each requested device, in the same order.
    async fn device_states(&self, devices: &[Id]) -> Result<Vec<DeviceSync>, AdapterError>;
}

type States = BTreeMap<Id, (Option<String>, DeviceSyncStatus)>;

/// Pretends to deploy in a few stages over three seconds.
pub struct MockDeployAdapter {
    duration: Duration,
    states: Arc<Mutex<States>>,
}

impl Default for MockDeployAdapter {
    fn default() -> Self {
        Self::with_duration(Duration::from_secs(3))
    }
}

impl MockDeployAdapter {
    #[must_use]
    pub fn with_duration(duration: Duration) -> Self {
        Self {
            duration,
            states: Arc::default(),
        }
    }
}

#[async_trait]
impl DeployAdapter for MockDeployAdapter {
    async fn deploy(
        &self,
        commit_sha: &str,
        devices: &[Id],
    ) -> Result<ProgressStream, AdapterError> {
        {
            let mut states = self.states.lock().unwrap_or_else(PoisonError::into_inner);
            for device in devices {
                let state = states
                    .entry(device.clone())
                    .or_insert((None, DeviceSyncStatus::Unknown));
                state.1 = DeviceSyncStatus::Syncing;
            }
            drop(states);
        }
        let states = Arc::clone(&self.states);
        let commit_sha = commit_sha.to_owned();
        let devices = devices.to_vec();
        Ok(staged(
            &[
                "Fetching the new configuration",
                "Building packages",
                "Activating on devices",
            ],
            "All devices are up to date",
            self.duration,
            move || {
                let mut states = states.lock().unwrap_or_else(PoisonError::into_inner);
                for device in devices {
                    states.insert(device, (Some(commit_sha.clone()), DeviceSyncStatus::Synced));
                }
            },
        ))
    }

    async fn device_states(&self, devices: &[Id]) -> Result<Vec<DeviceSync>, AdapterError> {
        let known = self.states.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(devices
            .iter()
            .map(|device| {
                let (synced_commit_sha, status) = known
                    .get(device)
                    .cloned()
                    .unwrap_or((None, DeviceSyncStatus::Unknown));
                DeviceSync {
                    device_id: device.clone(),
                    synced_commit_sha,
                    status,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::JobStatus;

    #[tokio::test(start_paused = true)]
    async fn mock_deploy_streams_stages_for_three_seconds() {
        let adapter = MockDeployAdapter::default();
        let devices = [Id::new("server").unwrap()];
        let server_state = |adapter: &MockDeployAdapter| {
            let states = adapter.states.lock().unwrap();
            states.get("server").cloned()
        };
        assert_eq!(
            adapter.device_states(&devices).await.unwrap()[0].status,
            DeviceSyncStatus::Unknown
        );

        let started = tokio::time::Instant::now();
        let mut stream = adapter.deploy("abc123", &devices).await.unwrap();
        assert_eq!(
            server_state(&adapter),
            Some((None, DeviceSyncStatus::Syncing))
        );
        let mut events = Vec::new();
        while let Some(event) = stream.recv().await {
            events.push(event);
        }
        assert_eq!(started.elapsed(), Duration::from_secs(3));
        assert!(events.is_sorted_by_key(|event| event.percent));
        let (last, running) = events.split_last().unwrap();
        assert_eq!((last.percent, last.status), (100, JobStatus::Succeeded));
        assert_eq!(running.len(), 3);
        assert!(running.iter().all(|e| e.status == JobStatus::Running));

        let synced = &adapter.device_states(&devices).await.unwrap()[0];
        assert_eq!(synced.status, DeviceSyncStatus::Synced);
        assert_eq!(synced.synced_commit_sha.as_deref(), Some("abc123"));
    }

    #[tokio::test(start_paused = true)]
    async fn deploy_finishes_without_a_watcher() {
        let adapter = MockDeployAdapter::default();
        let devices = [Id::new("server").unwrap()];
        drop(adapter.deploy("abc123", &devices).await.unwrap());
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(
            adapter.device_states(&devices).await.unwrap()[0].status,
            DeviceSyncStatus::Synced
        );
    }
}
