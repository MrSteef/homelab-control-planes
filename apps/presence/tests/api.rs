#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

use std::{
    fs,
    path::Path,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use homelab_adapters::{
    AdapterError, HttpPresenceClient, PresenceAdapter,
    presence::{Heartbeat, Matrix, Recency, Row, TargetType},
};
use homelab_state_core::{AppInfo, StateRepo, StateRepoConfig};
use presence::{App, retention, router, store::Store};
use serde_json::{Value, json};
use sqlx::Row as _;
use tempfile::TempDir;
use tower::ServiceExt;

const SECRET: &str = "shared-secret";
const MINUTE: i64 = 60;
const DAY: i64 = 86_400;

/// Unix seconds. Every test runs in its own thread, so each has its own time.
const START: i64 = 1_800_000_000;
thread_local! {
    static NOW: AtomicI64 = const { AtomicI64::new(START) };
}

fn now() -> i64 {
    NOW.with(|now| now.load(Ordering::Relaxed))
}

fn set_now(at: i64) {
    NOW.with(|now| now.store(at, Ordering::Relaxed));
}

struct Harness {
    app: Arc<App>,
    router: Router,
    dir: TempDir,
}

impl Harness {
    async fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let data = dir.path().join("data");
        fs::create_dir(&data).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/valid/data");
        for file in fs::read_dir(fixtures).unwrap() {
            let file = file.unwrap();
            fs::copy(file.path(), data.join(file.file_name())).unwrap();
        }
        let init = Command::new("git")
            .args(["init", "--quiet"])
            .arg(dir.path())
            .status();
        assert!(init.unwrap().success());
        let repo = StateRepo::open(StateRepoConfig {
            path: dir.path().to_owned(),
            auto_push: false,
            app: AppInfo {
                name: "presence".into(),
                version: "0.0.0".into(),
            },
        })
        .await
        .unwrap();
        let store = Store::open(&dir.path().join("presence.sqlite"))
            .await
            .unwrap();
        let app = App::new(repo, store, SECRET.into(), now);
        Self {
            router: router(app.clone()),
            app,
            dir,
        }
    }

    async fn send(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let request = Request::get(path).header("X-Presence-Secret", SECRET);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    async fn post(&self, body: Value) -> (StatusCode, Value) {
        let request = Request::post("/api/heartbeat")
            .header("X-Presence-Secret", SECRET)
            .header("content-type", "application/json");
        self.send(request.body(body.to_string().into()).unwrap())
            .await
    }

    /// Sends a heartbeat at `at` and returns whether it was recorded.
    async fn beat(&self, at: i64, user: &str, target_type: &str, target: &str) -> bool {
        set_now(at);
        let (status, body) = self
            .post(json!({ "user_id": user, "target_type": target_type, "target_id": target }))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["recorded"].as_bool().unwrap()
    }

    async fn matrix(&self) -> Matrix {
        let (status, body) = self.get("/api/matrix").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        serde_json::from_value(body).unwrap()
    }

    async fn event_times(&self) -> Vec<i64> {
        sqlx::query("SELECT seen_at FROM presence_events ORDER BY id")
            .fetch_all(self.app.store.pool())
            .await
            .unwrap()
            .iter()
            .map(|row| row.get(0))
            .collect()
    }

    fn set_retention(&self, days: &Value) {
        let path = self.dir.path().join("data/system.json");
        let mut system: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        system["maintenance"]["presence_history_retention_days"] = days.clone();
        fs::write(path, system.to_string()).unwrap();
    }
}

#[tokio::test]
async fn every_request_needs_the_secret() {
    let harness = Harness::new().await;
    let paths = [
        ("GET", "/api/matrix"),
        ("GET", "/api/user/mom/devices"),
        ("POST", "/api/heartbeat"),
        ("GET", "/api/heartbeat"),
        ("GET", "/unknown"),
        ("GET", "/"),
    ];
    for (method, path) in paths {
        for secret in [None, Some(""), Some("shared-secre"), Some("shared-secret2")] {
            let mut request = Request::builder().method(method).uri(path);
            if let Some(secret) = secret {
                request = request.header("X-Presence-Secret", secret);
            }
            let (status, body) = harness.send(request.body(Body::empty()).unwrap()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{path} {secret:?}");
            assert_eq!(body, Value::Null);
        }
    }
    assert_eq!(harness.get("/api/matrix").await.0, StatusCode::OK);
    assert_eq!(harness.get("/unknown").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn heartbeats_are_debounced_per_user_and_target() {
    let harness = Harness::new().await;
    assert!(harness.beat(START, "mom", "device", "server").await);
    assert!(!harness.beat(START + 59, "mom", "device", "server").await);
    // Others are not affected.
    assert!(harness.beat(START + 59, "stefan", "device", "server").await);
    assert!(
        harness
            .beat(START + 59, "mom", "device", "desktop-nixos")
            .await
    );
    assert!(harness.beat(START + 59, "mom", "web_app", "ai").await);
    // Counted from the last recorded one, not from the last attempt.
    assert!(harness.beat(START + 60, "mom", "device", "server").await);
    assert_eq!(
        harness.event_times().await,
        [START, START + 59, START + 59, START + 59, START + 60]
    );
    let matrix = harness.matrix().await;
    let server = &matrix.devices.columns[3];
    assert_eq!(server.target_id, "server");
    assert_eq!(server.last_seen_at, Some(START + 60));
}

#[tokio::test]
async fn heartbeats_must_name_something_that_exists() {
    let harness = Harness::new().await;
    let valid = json!({ "user_id": "mom", "target_type": "device", "target_id": "server" });
    let edits = [
        ("user_id", json!("nobody")),
        ("user_id", json!("Not An Id")),
        ("target_type", json!("phone")),
        ("target_id", json!("ai")),
        ("target_id", json!("")),
        ("device_commit_sha", json!("not-a-hash")),
        ("extra", json!(1)),
    ];
    for (key, value) in edits {
        let mut body = valid.clone();
        body[key] = value;
        let (status, _) = harness.post(body.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    for (target, expected) in [
        ("settings", StatusCode::OK),
        ("project:mail-guard", StatusCode::OK),
        ("mail-guard", StatusCode::UNPROCESSABLE_ENTITY),
        ("project:settings", StatusCode::UNPROCESSABLE_ENTITY),
        ("server", StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let body = json!({ "user_id": "mom", "target_type": "web_app", "target_id": target });
        assert_eq!(harness.post(body).await.0, expected, "{target}");
    }
    let web_app_with_commit = json!({
        "user_id": "mom", "target_type": "web_app", "target_id": "ai",
        "device_commit_sha": "0123456789abcdef",
    });
    let (status, _) = harness.post(web_app_with_commit).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn matrix_has_every_user_and_target_with_rollups() {
    use Recency::{Never, Older, Online, Recent, Today};

    let harness = Harness::new().await;
    let beats = [
        ("mom", "device", "server", 8 * DAY),
        ("mom", "device", "desktop-nixos", 2 * DAY),
        ("stefan", "device", "desktop-nixos", 3 * 60 * MINUTE),
        ("stefan", "device", "server", 2 * MINUTE),
        ("brother", "web_app", "project:home-dashboard", 7 * DAY),
        ("brother", "web_app", "code", MINUTE),
    ];
    for (user, target_type, target, age) in beats {
        harness.beat(START - age, user, target_type, target).await;
    }
    set_now(START);
    let matrix = harness.matrix().await;
    assert_eq!(matrix.generated_at, START);

    let grid = &matrix.devices;
    let columns: Vec<_> = grid
        .columns
        .iter()
        .map(|c| (c.target_id.as_str(), c.last_seen_at, c.recency))
        .collect();
    assert_eq!(
        columns,
        [
            ("chromebook-livingroom", None, Recency::Never),
            (
                "desktop-nixos",
                Some(START - 3 * 60 * MINUTE),
                Recency::Today
            ),
            ("laptop-brother", None, Recency::Never),
            ("server", Some(START - 2 * MINUTE), Recency::Online),
        ]
    );
    let summary = |row: &Row| {
        let cells: Vec<_> = row.cells.iter().map(|cell| cell.recency).collect();
        (row.user_id.to_string(), row.enabled, row.recency, cells)
    };
    assert_eq!(
        grid.rows.iter().map(summary).collect::<Vec<_>>(),
        [
            ("brother".into(), true, Never, vec![Never; 4]),
            ("grandpa".into(), false, Never, vec![Never; 4]),
            (
                "mom".into(),
                true,
                Recent,
                vec![Never, Recent, Never, Older]
            ),
            (
                "stefan".into(),
                true,
                Online,
                vec![Never, Today, Never, Online]
            ),
        ]
    );
    assert_eq!(grid.rows[2].last_seen_at, Some(START - 2 * DAY));

    let web_apps: Vec<_> = matrix
        .web_apps
        .columns
        .iter()
        .map(|c| c.target_id.as_str())
        .collect();
    assert_eq!(web_apps.len(), 15, "12 services and 3 online projects");
    assert_eq!(
        web_apps[12..],
        [
            "project:home-dashboard",
            "project:mail-guard",
            "project:moms-garden-blog"
        ]
    );
    let brother = &matrix.web_apps.rows[0];
    assert_eq!(brother.cells.len(), 15);
    assert_eq!(brother.cells[12].recency, Older, "exactly 7 days");
    assert_eq!(brother.recency, Online);
}

#[tokio::test]
async fn a_user_sees_only_their_own_devices() {
    let harness = Harness::new().await;
    let sha = "0123456789abcdef0123456789abcdef01234567";
    set_now(START);
    let (status, _) = harness
        .post(json!({
            "user_id": "mom", "target_type": "device", "target_id": "desktop-nixos",
            "device_commit_sha": sha,
        }))
        .await;
    assert_eq!(status, StatusCode::OK);
    harness.beat(START, "stefan", "device", "server").await;
    harness.beat(START, "mom", "web_app", "ai").await;
    // Reports no commit, which does not erase the known one.
    harness
        .beat(START + DAY, "mom", "device", "desktop-nixos")
        .await;

    let (status, body) = harness.get("/api/user/mom/devices").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "devices": [{
            "device_id": "desktop-nixos",
            "display_name": "Stefan Desktop",
            "last_seen_at": START + DAY,
            "recency": "online",
            "device_commit_sha": sha,
        }] })
    );
    let (_, body) = harness.get("/api/user/brother/devices").await;
    assert_eq!(body, json!({ "devices": [] }));
    let (status, _) = harness.get("/api/user/nobody/devices").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let matrix = harness.matrix().await;
    let desktop = &matrix.devices.columns[1];
    assert_eq!(desktop.device_commit_sha.as_deref(), Some(sha));
}

#[tokio::test]
async fn retention_deletes_only_old_events() {
    let harness = Harness::new().await;
    for age in [400, 31, 30, 1] {
        harness
            .beat(START - age * DAY, "mom", "device", "server")
            .await;
    }
    set_now(START);
    // The fixtures keep history forever.
    assert_eq!(retention::prune(&harness.app).await.unwrap(), 0);
    assert_eq!(harness.event_times().await.len(), 4);

    harness.set_retention(&json!(30));
    assert_eq!(retention::prune(&harness.app).await.unwrap(), 2);
    assert_eq!(harness.event_times().await, [START - 30 * DAY, START - DAY]);

    // The latest sighting stays, however old it is.
    harness.set_retention(&json!(1));
    set_now(START + 100 * DAY);
    assert_eq!(retention::prune(&harness.app).await.unwrap(), 2);
    let matrix = harness.matrix().await;
    assert_eq!(matrix.devices.rows[2].last_seen_at, Some(START - DAY));
}

#[tokio::test]
async fn the_database_uses_wal_and_survives_a_restart() {
    let harness = Harness::new().await;
    harness.beat(START, "mom", "device", "server").await;
    let mode = sqlx::query("PRAGMA journal_mode")
        .fetch_one(harness.app.store.pool())
        .await
        .unwrap();
    assert_eq!(mode.get::<String, _>(0), "wal");
    let reopened = Store::open(&harness.dir.path().join("presence.sqlite"))
        .await
        .unwrap();
    let sightings = reopened.sightings(TargetType::Device).await.unwrap();
    assert_eq!(sightings.len(), 1);
}

#[tokio::test]
async fn the_http_client_speaks_the_same_language() {
    let harness = Harness::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(axum::serve(listener, harness.router.clone()).into_future());
    let client = |secret: &'static str| {
        HttpPresenceClient::from_lookup(|name| {
            Some(match name {
                "PRESENCE_API_URL" => url.clone(),
                _ => secret.into(),
            })
        })
        .unwrap()
    };
    let heartbeat = Heartbeat {
        user_id: "mom".parse().unwrap(),
        target_type: TargetType::Device,
        target_id: "server".into(),
        device_commit_sha: None,
    };
    let presence = client(SECRET);
    assert!(presence.heartbeat(&heartbeat).await.unwrap().recorded);
    assert!(!presence.heartbeat(&heartbeat).await.unwrap().recorded);
    let devices = presence.user_devices(&heartbeat.user_id).await.unwrap();
    assert_eq!(devices.devices[0].device_id.as_str(), "server");
    assert_eq!(presence.matrix().await.unwrap().devices.rows.len(), 4);
    let error = presence
        .user_devices(&"nobody".parse().unwrap())
        .await
        .unwrap_err();
    assert!(matches!(error, AdapterError::NotFound(_)));
    let error = client("wrong").matrix().await.unwrap_err();
    assert!(error.to_string().contains("401"), "{error}");
}
