use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use homelab_adapters::{
    AdapterError, MockProjectProvisioner, ProjectProvisionerAdapter,
    progress::{JobStatus, ProgressEvent, ProgressStream},
    projects::{ProjectStatus, Snapshot, WordPressJob},
};
use homelab_state_core::{
    EntityKey,
    model::{Id, Project, RepoConfig},
};
pub use homelab_web::testing::*;
use laravel::testing::{TestResponse, prelude::*};
use serde_json::{Value, json};
use tokio::sync::mpsc;

// Stefan (admin) owns home-dashboard and mail-guard, Mom the websites
// family-recipes and moms-garden-blog, and Brother game-stats.
pub const DASHBOARD: &str = "home-dashboard";
pub const MAIL: &str = "mail-guard";
pub const RECIPES: &str = "family-recipes";
pub const BLOG: &str = "moms-garden-blog";
pub const STATS: &str = "game-stats";

pub fn create() -> Application {
    let app = homelab_web::testing::create(
        projects::configure(),
        env!("CARGO_MANIFEST_DIR"),
        "https://projects.family.com",
        &[
            ("ADAPTER_CLOUDFLARE", "dry_run"),
            ("ADAPTER_PROJECTS", "mock"),
        ],
    );
    let provisioner = MockProjectProvisioner::with_duration(Duration::ZERO);
    app.swap_as::<dyn ProjectProvisionerAdapter>(Arc::new(provisioner));
    app
}

/// Jobs that only finish when the test says so.
#[derive(Default)]
pub struct ManualProvisioner {
    pub started: Mutex<Vec<String>>,
    running: Mutex<BTreeMap<Id, mpsc::Sender<ProgressEvent>>>,
}

impl ManualProvisioner {
    pub fn install(app: &Application) -> Arc<Self> {
        let provisioner = Arc::new(Self::default());
        app.swap_as::<dyn ProjectProvisionerAdapter>(provisioner.clone());
        provisioner
    }

    pub fn started(&self) -> Vec<String> {
        self.started.lock().unwrap().clone()
    }

    fn begin(&self, project: &Id, what: String) -> ProgressStream {
        let (sender, stream) = mpsc::channel(1);
        self.running.lock().unwrap().insert(project.clone(), sender);
        self.started.lock().unwrap().push(what);
        stream
    }

    pub async fn report(&self, project: &str, percent: u8, message: &str, status: JobStatus) {
        let sender = self.running.lock().unwrap()[&id(project)].clone();
        let event = ProgressEvent {
            percent,
            message: message.into(),
            status,
        };
        sender.send(event).await.unwrap();
    }

    /// As if the process that does the work was killed.
    pub fn crash(&self, project: &str) {
        self.running.lock().unwrap().remove(&id(project));
    }
}

#[async_trait::async_trait]
impl ProjectProvisionerAdapter for ManualProvisioner {
    async fn provision(&self, id: &Id, project: &Project) -> Result<ProgressStream, AdapterError> {
        Ok(self.begin(id, format!("provision {id}: {}", project.description)))
    }

    async fn status(&self, _: &Id) -> Result<ProjectStatus, AdapterError> {
        Err(offline("provisioner"))
    }

    async fn sync_mirror(&self, id: &Id, _: &RepoConfig) -> Result<ProgressStream, AdapterError> {
        Ok(self.begin(id, format!("mirror {id}")))
    }

    async fn run_wordpress_job(
        &self,
        id: &Id,
        job: WordPressJob,
    ) -> Result<ProgressStream, AdapterError> {
        Ok(self.begin(id, format!("{job:?} {id}")))
    }

    async fn list_snapshots(&self, _: &Id) -> Result<Vec<Snapshot>, AdapterError> {
        Err(offline("provisioner"))
    }
}

/// The project as the form of its page would send it.
pub async fn form(app: &Application, project: &str) -> Value {
    let found = state(app).await.projects.projects[&id(project)].clone();
    let etag = etag(app, EntityKey::Project(id(project))).await;
    json!({ "etag": etag, "project": found })
}

/// Saves the project after `change`.
pub async fn save(
    app: &Application,
    email: &str,
    project: &str,
    change: impl FnOnce(&mut Value),
) -> TestResponse {
    let mut form = form(app, project).await;
    change(&mut form["project"]);
    let path = format!("/projects/{project}");
    sign_in(app, email).send("PUT", &path, form).await
}

pub async fn jobs(app: &Application, email: &str, project: &str) -> Value {
    let path = format!("/projects/{project}/jobs");
    let response = sign_in(app, email).get_json(&path).await;
    response.assert_ok();
    json_of(&response)
}

/// Polls like an open page until no job is running, and returns the last one.
pub async fn finished(app: &Application, email: &str, project: &str) -> Value {
    for _ in 0..500 {
        let jobs = jobs(app, email, project).await;
        if jobs["running"].is_null() {
            return jobs["ended"].clone();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the job of {project} does not end");
}

/// Waits until `count` jobs were started.
pub async fn wait_for_start(provisioner: &ManualProvisioner, count: usize) {
    for _ in 0..500 {
        if provisioner.started().len() >= count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("only started {:?}", provisioner.started());
}

/// A user without projects.
pub async fn add_aunt(app: &Application) -> &'static str {
    edit(app, |state| {
        let mut aunt = state.access.users[&id("grandpa")].clone();
        aunt.enabled = true;
        aunt.email = "aunt@family.com".into();
        aunt.display_name = "Aunt".into();
        state.access.users.insert(id("aunt"), aunt);
    })
    .await;
    "aunt@family.com"
}

/// What is tried, and how it changes a project.
pub type Case = (&'static str, fn(&mut Value));
