//! `scripts/seed-dev-state.sh`

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use homelab_state_core::StateFile;
use tempfile::TempDir;

use crate::{
    household::{Household, git, seed},
    processes::{App, root},
};

fn run(arguments: &[&str], target: &Path) -> Output {
    let mut script = Command::new(root().join("scripts/seed-dev-state.sh"));
    script.args(arguments).arg(target).output().unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn all_apps_start_on_a_seeded_repository() {
    let household = Household::with(&App::ALL).await;
    for file in StateFile::ALL {
        let seeded = fs::read(household.state_path().join(file.path())).unwrap();
        let fixture = fs::read(root().join("fixtures/valid").join(file.path())).unwrap();
        assert!(seeded == fixture, "{file} is not the fixture");
    }
    for app in App::WEB {
        let page = household
            .browser(app, crate::household::STEFAN)
            .visit("/")
            .await;
        page.props();
    }
    // Starting and reading does not write anything.
    assert_eq!(household.git(&["rev-list", "--count", "HEAD"]).trim(), "1");
    household.assert_healthy().await;
}

#[test]
fn seeding_never_overwrites_work_by_accident() {
    let directory = TempDir::new().unwrap();
    let target = directory.path().join("dev-state");
    seed(&target);
    let head = git(&target, &["rev-parse", "HEAD"]);
    let file = target.join("data/apps.json");
    fs::write(&file, "changed").unwrap();

    let refused = run(&[], &target);
    assert!(!refused.status.success());
    assert!(
        String::from_utf8(refused.stderr)
            .unwrap()
            .contains("--force")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "changed");
    assert_eq!(git(&target, &["rev-parse", "HEAD"]), head);

    assert!(run(&["--force"], &target).status.success());
    assert_ne!(fs::read_to_string(&file).unwrap(), "changed");

    // Not even with `--force`, if it is something else.
    let clone = directory.path().join("homelab-state");
    fs::create_dir(&clone).unwrap();
    fs::write(clone.join("precious"), "").unwrap();
    assert!(!run(&["--force"], &clone).status.success());
    assert!(clone.join("precious").exists());
}
