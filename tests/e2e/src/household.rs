//! All four apps on one fresh state repository, and the people who use them.

use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, LazyLock},
    time::Duration,
};

use homelab_auth::{IssuerConfig, testing::EphemeralIssuer};
use homelab_state_core::{
    AppInfo, EntityKey, HomelabState, StateFile, StateRepo, StateRepoConfig, StateSnapshot,
    model::Id,
};
use reqwest::{Client, Method, StatusCode, redirect::Policy};
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::processes::{App, Process, Variables, binary, free_port, root};

pub const STEFAN: &str = "stefan@family.com";
pub const MOM: &str = "mom@family.com";
pub const BROTHER: &str = "brother@family.com";

const CLOUDFLARE: &str = "https://your-team.cloudflareaccess.com";
const POCKET_ID: &str = "https://id.family.com";
pub const PRESENCE_SECRET: &str = "only-for-this-test";

/// Has the key pair that the debug binaries trust through
/// `DEV_TEST_JWKS_PATH`. The verifier is the one that runs in production.
static ISSUER: LazyLock<EphemeralIssuer> = LazyLock::new(|| {
    EphemeralIssuer::generate(IssuerConfig {
        issuer: CLOUDFLARE.into(),
        audience: "replaced per app".into(),
    })
    .unwrap()
});

pub fn audience(app: App) -> String {
    format!("cloudflare-audience-of-{}", app.name())
}

/// What Cloudflare Access adds to a request for `app`.
pub fn cloudflare_token(app: App, email: &str) -> String {
    let mut claims = ISSUER.claims(email);
    claims["aud"] = json!([audience(app)]);
    ISSUER.sign(&claims).unwrap()
}

/// What oauth2-proxy adds to a request for `app` on the LAN.
pub fn pocket_id_token(app: App, email: &str) -> String {
    let mut claims = ISSUER.claims(email);
    claims["iss"] = POCKET_ID.into();
    claims["aud"] = app.name().into();
    ISSUER.sign(&claims).unwrap()
}

pub fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

pub fn git(directory: &Path, args: &[&str]) -> String {
    let mut git = Command::new("git");
    let output = git.arg("-C").arg(directory).args(args).output().unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

pub fn seed(target: &Path) {
    let script = root().join("scripts/seed-dev-state.sh");
    let output = Command::new(script).arg(target).output().unwrap();
    assert!(output.status.success(), "{output:?}");
}

pub struct Answer {
    pub status: StatusCode,
    pub body: Value,
}

impl Answer {
    /// Inertia follows a successful change with a redirect.
    #[track_caller]
    pub fn assert_saved(&self) {
        assert!(
            self.status.is_redirection(),
            "{}: {}",
            self.status,
            self.body
        );
    }

    /// Refused with status `422`, and every one of `reasons` in the answer.
    #[track_caller]
    pub fn assert_refused(&self, reasons: &[&str]) {
        assert_eq!(
            self.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            self.body
        );
        let body = self.body.to_string();
        for reason in reasons {
            assert!(body.contains(reason), "{reason:?} is not in {body}");
        }
    }

    #[track_caller]
    pub fn assert_conflict(&self) {
        assert_eq!(self.status, StatusCode::CONFLICT, "{}", self.body);
        assert_eq!(self.body["is_conflict"], true, "{}", self.body);
    }

    #[track_caller]
    pub fn props(&self) -> &Value {
        assert_eq!(self.status, StatusCode::OK, "{}", self.body);
        &self.body["props"]
    }
}

/// A browser of one user, on one app.
#[derive(Clone)]
pub struct Browser {
    client: Client,
    base: String,
    app: App,
    email: String,
}

impl Browser {
    async fn request(&self, method: Method, path: &str, page: bool, body: Option<Value>) -> Answer {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base))
            .header("host", self.app.host())
            .header(
                "cf-access-jwt-assertion",
                cloudflare_token(self.app, &self.email),
            )
            .header("cf-connecting-ip", "203.0.113.9")
            .header("sec-fetch-site", "same-origin")
            .header("user-agent", "Mozilla/5.0 (X11; Linux) Firefox/140.0");
        request = if page {
            // With this header, pages are answered with only their JSON.
            request
                .header("x-inertia", "true")
                .header("accept", "text/html, application/xhtml+xml")
        } else {
            request.header("accept", "application/json")
        };
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.unwrap();
        let status = response.status();
        let text = response.text().await.unwrap();
        let body = serde_json::from_str(&text).unwrap_or(Value::String(text));
        Answer { status, body }
    }

    /// Visits a page.
    pub async fn visit(&self, path: &str) -> Answer {
        self.request(Method::GET, path, true, None).await
    }

    /// Like a page that loads something by itself.
    pub async fn load(&self, path: &str) -> Answer {
        self.request(Method::GET, path, false, None).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Answer {
        self.request(Method::PUT, path, true, Some(body)).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Answer {
        self.request(Method::POST, path, true, Some(body)).await
    }

    pub async fn delete(&self, path: &str, body: Value) -> Answer {
        self.request(Method::DELETE, path, true, Some(body)).await
    }
}

/// The apps that run, and the directory with everything they write.
pub struct Household {
    pub processes: BTreeMap<App, Process>,
    ports: BTreeMap<App, u16>,
    pub repo: StateRepo,
    client: Client,
    // Last, so that it is deleted after the processes have ended.
    directory: Arc<TempDir>,
}

impl Household {
    /// A state repository from the seed script, and nothing that runs.
    pub async fn new() -> Self {
        let directory = TempDir::new().unwrap();
        let state = directory.path().join("dev-state");
        seed(&state);
        let keys = serde_json::to_string(&ISSUER.jwks().unwrap()).unwrap();
        fs::write(directory.path().join("jwks.json"), keys).unwrap();
        for app in App::WEB {
            // Without the assets, so that the tests do not need `npm`.
            let base = directory.path().join(app.name());
            fs::create_dir(&base).unwrap();
            let resources = root().join("apps").join(app.name()).join("resources");
            symlink(resources, base.join("resources")).unwrap();
        }
        let repo = StateRepo::open(StateRepoConfig {
            path: state,
            auto_push: false,
            app: AppInfo {
                name: "e2e".into(),
                version: "0.0.0".into(),
            },
        });
        Self {
            processes: BTreeMap::new(),
            ports: App::ALL.map(|app| (app, free_port())).into(),
            repo: repo.await.unwrap(),
            client: Client::builder()
                .redirect(Policy::none())
                .no_proxy()
                .build()
                .unwrap(),
            directory: Arc::new(directory),
        }
    }

    pub async fn with(apps: &[App]) -> Self {
        let mut household = Self::new().await;
        for app in apps {
            household.start(*app).await;
        }
        household
    }

    pub fn directory(&self) -> &Path {
        self.directory.path()
    }

    pub fn state_path(&self) -> &Path {
        self.repo.path()
    }

    /// The `.env.example` of `app`, with only what a person has to fill in
    /// and what differs per test.
    pub fn variables(&self, app: App) -> Variables {
        let path = |name: &str| self.directory().join(name).to_str().unwrap().to_owned();
        let mut variables = app.example_variables();
        let presence = format!("http://127.0.0.1:{}", self.ports[&App::Presence]);
        variables.extend(
            [
                (
                    "STATE_REPO_PATH",
                    self.state_path().to_str().unwrap().into(),
                ),
                ("APP_PORT", self.ports[&app].to_string()),
                ("PRESENCE_API_SECRET", PRESENCE_SECRET.into()),
            ]
            .map(|(name, value)| (name.into(), value)),
        );
        if app == App::Presence {
            variables.insert("PRESENCE_DATABASE_PATH".into(), path("presence.sqlite"));
        } else {
            variables.extend(
                [
                    ("APP_BASE_PATH", path(app.name())),
                    // 32 bytes, for these tests only.
                    ("APP_KEY", format!("base64:{}=", "A".repeat(43))),
                    ("APP_URL", format!("https://{}", app.host())),
                    ("CF_ACCESS_AUD", audience(app)),
                    ("DEV_TEST_JWKS_PATH", path("jwks.json")),
                    ("PRESENCE_API_URL", presence),
                ]
                .map(|(name, value)| (name.into(), value)),
            );
        }
        variables
    }

    /// Starts `app`, also again after it was stopped. It keeps its port.
    pub async fn start(&mut self, app: App) {
        let mut process = Process::spawn(app, binary(app), &self.variables(app), self.directory());
        if let Err(log) = process.ready().await {
            panic!("{} did not start:\n{log}", app.name());
        }
        self.processes.insert(app, process);
    }

    pub async fn stop(&mut self, app: App) {
        self.processes.remove(&app).unwrap().stop().await;
    }

    pub fn url(&self, app: App) -> String {
        format!("http://127.0.0.1:{}", self.ports[&app])
    }

    pub const fn client(&self) -> &Client {
        &self.client
    }

    pub fn browser(&self, app: App, email: &str) -> Browser {
        self.browser_at(app, self.url(app), email)
    }

    /// For a second process of the same app.
    pub fn browser_at(&self, app: App, base: String, email: &str) -> Browser {
        Browser {
            client: self.client.clone(),
            base,
            app,
            email: email.into(),
        }
    }

    pub async fn snapshot(&self) -> StateSnapshot {
        self.repo.read_snapshot().await.unwrap()
    }

    pub async fn state(&self) -> HomelabState {
        self.snapshot().await.state
    }

    pub async fn etag(&self, entity: EntityKey) -> String {
        self.snapshot().await.etag(entity).unwrap().etag
    }

    pub fn git(&self, args: &[&str]) -> String {
        git(self.state_path(), args)
    }

    pub fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// The commits since `start`, oldest first.
    pub fn commits_since(&self, start: &str) -> Vec<Commit> {
        let range = format!("{start}..HEAD");
        let shas = self.git(&["rev-list", "--reverse", &range]);
        shas.lines().map(|sha| Commit::read(self, sha)).collect()
    }

    /// Everything that must hold after any number of changes: valid files in
    /// their one canonical form, all of it committed, on one intact branch.
    pub async fn assert_healthy(&self) {
        let state = self.state().await;
        state.validate().unwrap();
        for file in StateFile::ALL {
            let on_disk = fs::read_to_string(self.state_path().join(file.path())).unwrap();
            assert_eq!(state.to_json(file).unwrap(), on_disk, "{file}");
        }
        assert_eq!(self.git(&["status", "--porcelain"]), "");
        assert_eq!(self.git(&["rev-list", "--merges", "HEAD"]), "");
        self.git(&["fsck", "--strict", "--no-dangling"]);
        assert!(!self.state_path().join(".git/index.lock").exists());
        for process in self.processes.values() {
            let log = process.log();
            assert!(!log.contains("index.lock"), "{log}");
            assert!(!log.contains("panicked"), "{log}");
        }
    }
}

/// The user form of the settings app for the current state of `user`.
pub async fn user_form(household: &Household, user: &str) -> Value {
    let found = &household.state().await.access.users[&id(user)];
    let mut form = serde_json::to_value(found).unwrap();
    form.as_object_mut().unwrap().remove("inboxes").unwrap();
    let etag = household.etag(EntityKey::User(id(user))).await;
    json!({ "etag": etag, "user": form })
}

/// The form on the page of a project for its current state.
pub async fn project_form(household: &Household, project: &str) -> Value {
    let found = &household.state().await.projects.projects[&id(project)];
    let etag = household.etag(EntityKey::Project(id(project))).await;
    json!({ "etag": etag, "project": found })
}

pub struct Commit {
    pub author: String,
    pub committer: String,
    pub summary: String,
    pub files: Vec<PathBuf>,
    trailers: Vec<(String, String)>,
}

impl Commit {
    fn read(household: &Household, sha: &str) -> Self {
        let show = |format: &str| {
            let format = format!("--format={format}");
            household.git(&["show", "--no-patch", &format, sha])
        };
        let files = household.git(&["diff-tree", "--no-commit-id", "--name-only", "-r", sha]);
        let trailers = show("%(trailers:only,unfold)");
        Self {
            author: show("%an <%ae>").trim().to_owned(),
            committer: show("%cn <%ce>").trim().to_owned(),
            summary: show("%s").trim().to_owned(),
            files: files.lines().map(PathBuf::from).collect(),
            trailers: trailers
                .lines()
                .filter_map(|line| line.split_once(": "))
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .collect(),
        }
    }

    /// All values of a trailer, sorted.
    pub fn trailer(&self, name: &str) -> Vec<&str> {
        let named = self.trailers.iter().filter(|(found, _)| found == name);
        let mut values: Vec<_> = named.map(|(_, value)| value.as_str()).collect();
        values.sort_unstable();
        values
    }

    /// Asserts everything in the audit trail that is the same for all changes
    /// that a [`Browser`] makes.
    #[track_caller]
    pub fn assert_audited(&self, app: App, user: &str) {
        assert_eq!(
            self.committer,
            format!("{} <control-plane@family.com>", app.name())
        );
        assert_eq!(self.trailer("Initiated-By"), [user]);
        assert_eq!(self.trailer("Origin-Host"), [app.host()]);
        assert_eq!(self.trailer("Client-Device"), ["Firefox on Linux"]);
        assert_eq!(self.trailer("Client-IP"), ["203.0.113.9"]);
        assert_eq!(self.trailer("Change-Summary"), [self.summary.as_str()]);
        assert_eq!(self.trailer("App-Version").len(), 1);
    }
}

/// Asks again until `check` accepts the answer.
pub async fn eventually<T, F: Future<Output = T>>(
    ask: impl Fn() -> F,
    check: impl Fn(&T) -> bool,
) -> T {
    for _ in 0..500 {
        let answer = ask().await;
        if check(&answer) {
            return answer;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("this never happened");
}
