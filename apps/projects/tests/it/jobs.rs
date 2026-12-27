//! Longer work, which open pages follow by asking how far it is.

use homelab_adapters::progress::JobStatus;
use laravel::testing::{TestResponse, prelude::*};
use serde_json::{Value, json};

use crate::support::*;

async fn start(app: &Application, email: &str, project: &str, job: &str) -> TestResponse {
    let path = format!("/projects/{project}/jobs/{job}");
    sign_in(app, email).send("POST", &path, json!({})).await
}

async fn rollback(app: &Application, email: &str, snapshot: Option<&str>) -> TestResponse {
    let path = "/projects/moms-garden-blog/jobs/rollback-production";
    let body = json!({ "snapshot_id": snapshot });
    sign_in(app, email).send("POST", path, body).await
}

async fn snapshots(app: &Application, email: &str) -> Vec<String> {
    let path = "/projects/moms-garden-blog/snapshots";
    let response = sign_in(app, email).get_json(path).await;
    response.assert_ok();
    let snapshots = json_of(&response);
    let snapshots = snapshots.as_array().unwrap().iter();
    snapshots
        .map(|snapshot| {
            assert!(snapshot["created_at"].is_i64());
            snapshot["id"].as_str().unwrap().to_owned()
        })
        .collect()
}

/// The whole life of a website, for its owner and for an admin.
#[laravel::test(app = create)]
async fn a_website_is_copied_promoted_and_rolled_back(app: Application) {
    let before = head(&app).await;
    for (backups, email) in [(1, MOM), (2, ADMIN)] {
        start(&app, email, BLOG, "copy-production-to-staging")
            .await
            .assert_redirect();
        let ended = finished(&app, email, BLOG).await;
        assert_eq!(ended["kind"], "copy_production_to_staging");
        assert_eq!(ended["status"], "succeeded");

        start(&app, email, BLOG, "promote-staging-to-production")
            .await
            .assert_redirect();
        let ended = finished(&app, email, BLOG).await;
        assert_eq!(ended["kind"], "promote_staging_to_production");
        // Taken automatically.
        let snapshots = snapshots(&app, email).await;
        assert_eq!(snapshots.len(), backups);

        rollback(&app, email, Some(&snapshots[0]))
            .await
            .assert_redirect();
        let ended = finished(&app, email, BLOG).await;
        assert_eq!(ended["kind"], "rollback_production");
        assert_eq!(ended["status"], "succeeded");
    }
    // These are not changes of the configuration.
    assert_eq!(head(&app).await, before);
}

#[laravel::test(app = create)]
async fn a_rollback_needs_an_existing_snapshot(app: Application) {
    for snapshot in [None, Some("pre-promote-7")] {
        rollback(&app, MOM, snapshot).await.assert_status(422);
    }
    assert_eq!(jobs(&app, MOM, BLOG).await["running"], Value::Null);
}

#[laravel::test(app = create)]
async fn only_ten_snapshots_are_offered(app: Application) {
    for _ in 0..11 {
        let promoted = start(&app, MOM, BLOG, "promote-staging-to-production").await;
        promoted.assert_redirect();
        finished(&app, MOM, BLOG).await;
    }
    let snapshots = snapshots(&app, MOM).await;
    assert_eq!(snapshots.len(), 10);
    assert_eq!(snapshots[0], "pre-promote-11");
}

#[laravel::test(app = create)]
async fn both_environments_have_to_exist(app: Application) {
    for job in [
        "copy-production-to-staging",
        "promote-staging-to-production",
    ] {
        // Its production has no domain yet.
        start(&app, MOM, RECIPES, job).await.assert_status(422);
    }
}

#[laravel::test(app = create)]
async fn open_pages_can_ask_how_far_a_job_is(app: Application) {
    let provisioner = ManualProvisioner::install(&app);
    let nothing = json!({ "running": null, "ended": null });
    assert_eq!(jobs(&app, MOM, BLOG).await, nothing);

    start(&app, MOM, BLOG, "copy-production-to-staging")
        .await
        .assert_redirect();
    wait_for_start(&provisioner, 1).await;
    provisioner
        .report(BLOG, 40, "Copying files", JobStatus::Running)
        .await;
    let mut status = jobs(&app, MOM, BLOG).await;
    for _ in 0..100 {
        if status["running"]["percent"] == 40 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        status = jobs(&app, MOM, BLOG).await;
    }
    let expected = json!({
        "running": {
            "number": 1,
            "kind": "copy_production_to_staging",
            "percent": 40,
            "message": "Copying files",
            "status": "running",
        },
        "ended": null,
    });
    assert_eq!(status, expected);
    // A page that opens halfway starts from there, also while the server
    // cannot say what runs.
    let page = props(&sign_in(&app, MOM).get("/projects/moms-garden-blog").await);
    assert_eq!(page["jobs"], expected);
    assert_eq!(page["status"], Value::Null);

    // One at a time for each project.
    let second = start(&app, MOM, BLOG, "promote-staging-to-production").await;
    second.assert_status(409);
    assert_eq!(json_of(&second)["is_conflict"], false);
    start(&app, BROTHER, STATS, "sync-mirror")
        .await
        .assert_redirect();
    wait_for_start(&provisioner, 2).await;
    assert_eq!(
        provisioner.started(),
        [
            "CopyProductionToStaging moms-garden-blog",
            "mirror game-stats"
        ]
    );

    provisioner.crash(BLOG);
    let ended = finished(&app, MOM, BLOG).await;
    assert_eq!(
        (&ended["number"], &ended["status"]),
        (&json!(1), &json!("failed"))
    );
}

#[laravel::test(app = create)]
async fn a_change_during_a_job_follows_after_it(app: Application) {
    let provisioner = ManualProvisioner::install(&app);
    start(&app, MOM, BLOG, "promote-staging-to-production")
        .await
        .assert_redirect();
    wait_for_start(&provisioner, 1).await;
    for description in ["One", "Two"] {
        let saved = save(&app, MOM, BLOG, |p| p["description"] = description.into()).await;
        saved.assert_redirect();
    }
    assert_eq!(provisioner.started().len(), 1);
    provisioner
        .report(BLOG, 100, "Out of space", JobStatus::Failed)
        .await;
    wait_for_start(&provisioner, 2).await;
    // Only the newest version.
    assert_eq!(provisioner.started()[1], "provision moms-garden-blog: Two");
    // How the first one ended is not lost.
    let status = jobs(&app, MOM, BLOG).await;
    assert_eq!(status["running"]["kind"], "provision");
    assert_eq!(status["ended"]["message"], "Out of space");

    provisioner
        .report(BLOG, 100, "Done", JobStatus::Succeeded)
        .await;
    assert_eq!(finished(&app, MOM, BLOG).await["status"], "succeeded");
    assert_eq!(provisioner.started().len(), 2);
}

#[laravel::test(app = create)]
async fn details_of_an_outage_stay_in_the_log(app: Application) {
    ManualProvisioner::install(&app);
    let response = sign_in(&app, MOM)
        .get_json("/projects/moms-garden-blog/snapshots")
        .await;
    response.assert_status(502);
    assert!(!response.text().contains("cannot connect"));
}
