//! The real application on a temporary copy of the fixtures. Users sign in
//! with real tokens from a throwaway issuer; the verifier is the one that runs
//! in production.

use std::{
    fs,
    path::Path,
    process::Command,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

use homelab_adapters::{
    AdapterError, DeployAdapter, MockDeployAdapter, PresenceAdapter,
    deploy::DeviceSync,
    presence::{Heartbeat, HeartbeatReceipt, Matrix, UserDevices},
    progress::{JobStatus, ProgressEvent, ProgressStream},
};
use homelab_auth::{AuthConfig, Authenticator, IssuerConfig, testing::EphemeralIssuer};
use homelab_state_core::{
    CommitMeta, EntityKey, HomelabState, StateRepo, StateSnapshot,
    model::{AppsUser, Id, PackageName},
};
use laravel::testing::{TestResponse, prelude::*};
use serde_json::Value;
use tempfile::TempDir;
use tokio::sync::mpsc;

pub const ADMIN: &str = "stefan@family.com";
pub const MOM: &str = "mom@family.com";
pub const BROTHER: &str = "brother@family.com";

static ISSUER: LazyLock<EphemeralIssuer> = LazyLock::new(|| {
    EphemeralIssuer::generate(IssuerConfig {
        issuer: "https://your-team.cloudflareaccess.com".into(),
        audience: "test-audience".into(),
    })
    .unwrap()
});

pub fn token(email: &str) -> String {
    ISSUER.token(email).unwrap()
}

fn seed() -> TempDir {
    let dir = TempDir::new().unwrap();
    let data = dir.path().join("data");
    fs::create_dir(&data).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/valid/data");
    for file in fs::read_dir(fixtures).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), data.join(file.file_name())).unwrap();
    }
    git(dir.path(), &["init", "--quiet"]);
    git(dir.path(), &["add", "."]);
    let identity = ["-c", "user.name=Seed", "-c", "user.email=seed@localhost"];
    let commit = ["commit", "--quiet", "-m", "Seed"];
    git(dir.path(), &[&identity[..], &commit[..]].concat());
    dir
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git").arg("-C").arg(dir).args(args).output();
    let output = output.unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

pub fn create() -> Application {
    let dir = seed();
    let path = dir.path().to_str().unwrap().to_owned();
    let app = app::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("ADAPTER_CATALOG", "static"),
            ("ADAPTER_DEPLOY", "mock"),
            ("APP_HOST", "127.0.0.1"),
            ("APP_PORT", "8000"),
            ("APP_URL", "https://app-store.family.com"),
            ("CF_ACCESS_AUD", "test-audience"),
            ("GIT_AUTO_PUSH", "false"),
            ("OIDC_CLIENT_ID", "test-client"),
            ("PRESENCE_API_SECRET", "secret"),
            ("PRESENCE_API_URL", "http://127.0.0.1:9"),
            // The test harness would turn broadcasts off.
            ("BROADCAST_CONNECTION", "reverb"),
            // Nobody listens there; tests look at the broadcasts themselves.
            ("REVERB_APP_ID", "app-store"),
            ("REVERB_APP_KEY", "test-key"),
            ("REVERB_APP_SECRET", "test-secret"),
            ("REVERB_HOST", "127.0.0.1"),
            ("REVERB_PORT", "9"),
            ("SESSION_DRIVER", "memory"),
            ("STATE_REPO_PATH", &path),
        ])
        .with_services(|app| {
            // Deleted together with the application.
            app.instance(dir);
        })
        .create();
    let issuer = ISSUER.source().unwrap();
    let config = AuthConfig {
        cloudflare: IssuerConfig {
            issuer: "https://your-team.cloudflareaccess.com".into(),
            audience: "test-audience".into(),
        },
        cloudflare_jwks_url: String::new(),
        pocket_id: IssuerConfig {
            issuer: "https://id.family.com".into(),
            audience: "test-client".into(),
        },
        pocket_id_jwks_url: String::new(),
    };
    app.swap(Authenticator::with_sources(&config, issuer.clone(), issuer));
    app.swap_as::<dyn PresenceAdapter>(Arc::new(StubPresence));
    let deploy = MockDeployAdapter::with_duration(Duration::ZERO);
    app.swap_as::<dyn DeployAdapter>(Arc::new(deploy));
    app
}

pub struct StubPresence;

#[async_trait::async_trait]
impl PresenceAdapter for StubPresence {
    async fn matrix(&self) -> Result<Matrix, AdapterError> {
        Err(offline("presence"))
    }

    async fn user_devices(&self, _: &Id) -> Result<UserDevices, AdapterError> {
        Err(offline("presence"))
    }

    async fn heartbeat(&self, _: &Heartbeat) -> Result<HeartbeatReceipt, AdapterError> {
        Err(offline("presence"))
    }
}

fn offline(system: &'static str) -> AdapterError {
    AdapterError::External {
        system,
        message: "cannot connect".into(),
    }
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

/// The browser of one user.
pub struct Client<'a> {
    app: &'a Application,
    token: String,
}

pub fn sign_in<'a>(app: &'a Application, email: &str) -> Client<'a> {
    Client {
        app,
        token: token(email),
    }
}

impl Client<'_> {
    pub async fn get(&self, path: &str) -> TestResponse {
        self.app
            .get(path)
            .header("cf-access-jwt-assertion", &self.token)
            .header("cf-connecting-ip", "203.0.113.9")
            .await
    }

    /// Sends a change the way Inertia does.
    pub async fn send(&self, method: &str, path: &str, body: Value) -> TestResponse {
        let request = match method {
            "POST" => self.app.post(path),
            "PUT" => self.app.put(path),
            "DELETE" => self.app.delete(path),
            _ => panic!("unexpected method {method}"),
        };
        request
            .header("cf-access-jwt-assertion", &self.token)
            .header("cf-connecting-ip", "203.0.113.9")
            .header("user-agent", "Mozilla/5.0 (X11; Linux) Firefox/140.0")
            .header("x-inertia", "true")
            .json(body)
            .header("accept", "text/html, application/xhtml+xml")
            .await
    }
}

pub async fn snapshot(app: &Application) -> StateSnapshot {
    let repo = app.resolve::<StateRepo>().await;
    repo.read_snapshot().await.unwrap()
}

pub async fn state(app: &Application) -> HomelabState {
    snapshot(app).await.state
}

pub async fn etag(app: &Application, entity: EntityKey) -> String {
    snapshot(app).await.etag(entity).unwrap().etag
}

pub async fn last_commit(app: &Application) -> String {
    let repo = app.resolve::<StateRepo>().await;
    git(repo.path(), &["log", "-1", "--format=%B"])
}

pub async fn head(app: &Application) -> String {
    let repo = app.resolve::<StateRepo>().await;
    git(repo.path(), &["rev-parse", "HEAD"]).trim().to_owned()
}

/// Changes the state like another process would.
pub async fn edit(app: &Application, change: impl FnOnce(&mut HomelabState) + Send + 'static) {
    let repo = app.resolve::<StateRepo>().await;
    let meta = CommitMeta::new(id("stefan"), [EntityKey::User(id("mom")).into()], "Edit");
    let change = |state: &mut HomelabState, _: &mut CommitMeta| {
        change(state);
        Ok(())
    };
    repo.mutate(None, change, meta).await.unwrap();
}

/// Takes the desktop of Brother away. He has no Chromebook.
pub async fn disable_desktop(app: &Application) {
    edit(app, |state| {
        let brother = state.access.users.get_mut(&id("brother")).unwrap();
        brother.features.web_desktop = false;
    })
    .await;
}

pub fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

pub fn package(value: &str) -> PackageName {
    PackageName::new(value).unwrap()
}

/// The entry of a user as `(profile, base_packages, add, remove)`.
pub fn entry(user: &AppsUser) -> Value {
    serde_json::json!([user.profile, user.base_packages, user.add, user.remove])
}

/// The error that a refused change was answered with.
pub fn failure(response: &TestResponse) -> Value {
    serde_json::from_str(&response.text()).unwrap()
}

/// Everything that a page was given.
pub fn props(page: &TestResponse) -> Value {
    page.assert_ok();
    serde_json::to_value(page.assert_inertia().page()).unwrap()["props"].clone()
}
