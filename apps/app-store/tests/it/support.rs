use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use homelab_adapters::{
    AdapterError, DeployAdapter, MockDeployAdapter,
    deploy::DeviceSync,
    progress::{JobStatus, ProgressEvent, ProgressStream},
};
use homelab_state_core::model::{AppsUser, Id, PackageName};
pub use homelab_web::testing::*;
use laravel::testing::prelude::*;
use serde_json::Value;
use tokio::sync::mpsc;

pub fn create() -> Application {
    let app = homelab_web::testing::create(
        app_store::configure(),
        env!("CARGO_MANIFEST_DIR"),
        "https://app-store.family.com",
        &[("ADAPTER_CATALOG", "static"), ("ADAPTER_DEPLOY", "mock")],
    );
    let deploy = MockDeployAdapter::with_duration(Duration::ZERO);
    app.swap_as::<dyn DeployAdapter>(Arc::new(deploy));
    app
}

/// Deploys that only finish when the test says so.
#[derive(Default)]
pub struct ManualDeploy {
    pub started: Mutex<Vec<(String, Vec<Id>)>>,
    running: Mutex<Option<mpsc::Sender<ProgressEvent>>>,
}

impl ManualDeploy {
    pub fn commits(&self) -> Vec<String> {
        let started = self.started.lock().unwrap();
        started.iter().map(|(commit, _)| commit.clone()).collect()
    }

    pub async fn report(&self, percent: u8, message: &str, status: JobStatus) {
        let sender = self.running.lock().unwrap().clone();
        let event = ProgressEvent {
            percent,
            message: message.into(),
            status,
        };
        sender.unwrap().send(event).await.unwrap();
    }

    /// As if the process that deploys was killed.
    pub fn crash(&self) {
        self.running.lock().unwrap().take();
    }
}

#[async_trait::async_trait]
impl DeployAdapter for ManualDeploy {
    async fn deploy(&self, commit: &str, devices: &[Id]) -> Result<ProgressStream, AdapterError> {
        let (sender, stream) = mpsc::channel(1);
        self.running.lock().unwrap().replace(sender);
        self.started
            .lock()
            .unwrap()
            .push((commit.to_owned(), devices.to_vec()));
        Ok(stream)
    }

    async fn device_states(&self, _: &[Id]) -> Result<Vec<DeviceSync>, AdapterError> {
        Err(offline("deploy"))
    }
}

/// Takes the desktop of Brother away. He has no Chromebook.
pub async fn disable_desktop(app: &Application) {
    edit(app, |state| {
        let brother = state.access.users.get_mut(&id("brother")).unwrap();
        brother.features.web_desktop = false;
    })
    .await;
}

pub fn package(value: &str) -> PackageName {
    PackageName::new(value).unwrap()
}

/// The entry of a user as `(profile, base_packages, add, remove)`.
pub fn entry(user: &AppsUser) -> Value {
    serde_json::json!([user.profile, user.base_packages, user.add, user.remove])
}
