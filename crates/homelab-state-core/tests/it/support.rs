use std::{
    path::{Path, PathBuf},
    process::Command,
};

use homelab_state_core::{
    AppInfo, CommitMeta, EntityKey, HomelabState, StateRepo, StateRepoConfig, model::Id,
};
use tempfile::TempDir;

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

pub fn fixture_dir() -> PathBuf {
    workspace_root().join("fixtures/valid")
}

pub fn fixture_state() -> HomelabState {
    HomelabState::load(&fixture_dir()).unwrap()
}

pub fn id(value: &str) -> Id {
    Id::new(value).unwrap()
}

pub fn app() -> AppInfo {
    AppInfo {
        name: "Homelab Settings".into(),
        version: "0.1.0+test".into(),
    }
}

/// A repository made by the real seed script, so that script is tested too.
pub fn seed() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let output = Command::new(workspace_root().join("scripts/seed-dev-state.sh"))
        .arg(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    dir
}

pub async fn open(dir: &Path) -> StateRepo {
    StateRepo::open(StateRepoConfig {
        path: dir.to_owned(),
        auto_push: false,
        app: app(),
    })
    .await
    .unwrap()
}

pub fn meta(by: &str, targets: &[EntityKey], summary: &str) -> CommitMeta {
    CommitMeta::new(id(by), targets.iter().cloned().map(Into::into), summary)
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args([
            "-c",
            "user.name=Tester",
            "-c",
            "user.email=tester@localhost",
            "-c",
            "commit.gpgSign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
