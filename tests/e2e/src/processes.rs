//! Building, starting and stopping the binaries.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::LazyLock,
    time::Duration,
};

use serde_json::Value;

/// Anything slower than this is stuck.
const START_TIMEOUT: Duration = Duration::from_secs(30);

pub type Variables = BTreeMap<String, String>;

pub fn root() -> &'static Path {
    static ROOT: LazyLock<PathBuf> = LazyLock::new(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        root.canonicalize().unwrap()
    });
    &ROOT
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum App {
    Presence,
    Settings,
    Store,
    Projects,
}

impl App {
    pub const ALL: [Self; 4] = [Self::Presence, Self::Settings, Self::Store, Self::Projects];
    pub const WEB: [Self; 3] = [Self::Settings, Self::Store, Self::Projects];

    /// Of the package, the binary and the directory in `apps`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Presence => "presence",
            Self::Settings => "settings",
            Self::Store => "app-store",
            Self::Projects => "projects",
        }
    }

    /// Its domain in the fixtures.
    pub const fn host(self) -> &'static str {
        match self {
            Self::Presence => "127.0.0.1",
            Self::Settings => "settings.family.com",
            Self::Store => "app-store.family.com",
            Self::Projects => "projects.family.com",
        }
    }

    pub fn example(self) -> PathBuf {
        root().join(match self {
            Self::Presence | Self::Settings => ".env.example",
            Self::Store => "apps/app-store/.env.example",
            Self::Projects => "apps/projects/.env.example",
        })
    }

    /// The variables of its `.env.example`, which is meant to be complete.
    pub fn example_variables(self) -> Variables {
        let text = fs::read_to_string(self.example()).unwrap();
        text.lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Debug,
    Release,
}

/// Builds all four binaries the way they are deployed: without the features
/// that `cargo test` turns on for the workspace.
pub fn build(profile: Profile) -> BTreeMap<&'static str, PathBuf> {
    let mut cargo = Command::new(env!("CARGO"));
    cargo
        .current_dir(root())
        .args(["build", "--locked", "--quiet", "--message-format=json"]);
    if profile == Profile::Release {
        cargo.arg("--release");
    }
    for app in App::ALL {
        cargo.args(["--package", app.name()]);
    }
    let output = cargo.stderr(Stdio::inherit()).output().unwrap();
    assert!(output.status.success(), "the binaries do not build");
    let messages = String::from_utf8(output.stdout).unwrap();
    let built: BTreeMap<_, _> = messages
        .lines()
        .filter_map(|line| {
            let message: Value = serde_json::from_str(line).unwrap();
            let path = message["executable"].as_str()?;
            let name = message["target"]["name"].as_str()?;
            let app = App::ALL.into_iter().find(|app| app.name() == name)?;
            Some((app.name(), PathBuf::from(path)))
        })
        .collect();
    assert_eq!(built.len(), App::ALL.len(), "{built:?}");
    built
}

pub fn binary(app: App) -> &'static Path {
    static BINARIES: LazyLock<BTreeMap<&str, PathBuf>> = LazyLock::new(|| build(Profile::Debug));
    &BINARIES[app.name()]
}

pub fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A running binary. Killed when dropped.
pub struct Process {
    pub app: App,
    pub port: u16,
    child: Child,
    log: PathBuf,
}

impl Process {
    /// Only `variables` are set, and nothing from the environment or the
    /// `.env` of whoever runs the tests. `directory` is for its log.
    pub fn spawn(app: App, binary: &Path, variables: &Variables, directory: &Path) -> Self {
        // Empty in a test of what happens then.
        let port: u16 = variables["APP_PORT"].parse().unwrap_or_default();
        let log = directory.join(format!("{}-{port}.log", app.name()));
        let output = File::create(&log).unwrap();
        let child = Command::new(binary)
            .current_dir(directory)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", directory)
            .envs(variables)
            .stdin(Stdio::null())
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap();
        Self {
            app,
            port,
            child,
            log,
        }
    }

    pub fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap()
    }

    /// Waits until it answers requests, or returns its log if it exits first.
    pub async fn ready(&mut self) -> Result<(), String> {
        let answers = async {
            loop {
                if self.child.try_wait().unwrap().is_some() {
                    return Err(self.log());
                }
                let address = ("127.0.0.1", self.port);
                if tokio::net::TcpStream::connect(address).await.is_ok() {
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let result = tokio::time::timeout(START_TIMEOUT, answers).await;
        result.unwrap_or_else(|_| panic!("{} does not start:\n{}", self.app.name(), self.log()))
    }

    /// Stops it like systemd does, and waits until it is gone.
    pub async fn stop(mut self) {
        let pid = self.child.id().to_string();
        let kill = Command::new("kill").args(["-TERM", &pid]).status();
        assert!(kill.unwrap().success());
        for _ in 0..1000 {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "{status}:\n{}", self.log());
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("{} does not stop", self.app.name());
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // Fails if it has already ended, which is fine.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
