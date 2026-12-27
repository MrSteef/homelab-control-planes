//! Changes reach the devices, and open pages can follow that.

use std::{sync::Arc, time::Duration};

use app::services::{DeployStatus, DeployUpdated, Deployments};
use homelab_adapters::{DeployAdapter, progress::JobStatus};
use laravel::{broadcast, testing::prelude::*};
use serde_json::{Value, json};

use crate::support::*;

/// Waits until the deploy looks as expected.
async fn wait_for(app: &Application, expected: impl Fn(&DeployStatus) -> bool) -> DeployStatus {
    let deployments = app.resolve::<Deployments>().await;
    for _ in 0..500 {
        if let Some(status) = deployments.status().filter(&expected) {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the deploy stays at {:?}", deployments.status());
}

async fn install(app: &Application, package: &str) {
    let path = format!("/users/mom/packages/{package}");
    let response = sign_in(app, MOM).send("PUT", &path, json!({})).await;
    response.assert_redirect();
}

fn manual(app: &Application) -> Arc<ManualDeploy> {
    let deploy = Arc::new(ManualDeploy::default());
    app.swap_as::<dyn DeployAdapter>(deploy.clone());
    deploy
}

#[laravel::test(app = create)]
async fn a_change_is_deployed_to_all_devices(app: Application) {
    let deploy = manual(&app);
    let page = props(&sign_in(&app, MOM).get("/").await);
    assert_eq!(page["deploy"], Value::Null);

    install(&app, "krita").await;
    wait_for(&app, |_| !deploy.commits().is_empty()).await;
    let devices = state(&app).await.system.devices.into_keys().collect();
    let expected = [(head(&app).await, devices)];
    assert_eq!(*deploy.started.lock().unwrap(), expected);

    // Nothing changed, so there is nothing to deploy.
    install(&app, "krita").await;
    deploy.report(100, "Done", JobStatus::Succeeded).await;
    wait_for(&app, |status| {
        status.progress.status == JobStatus::Succeeded
    })
    .await;
    assert_eq!(deploy.commits().len(), 1);
}

#[laravel::test(app = create)]
async fn progress_is_a_live_prop(app: Application) {
    let broadcasts = broadcast::fake();
    let deploy = manual(&app);
    install(&app, "krita").await;
    wait_for(&app, |_| !deploy.commits().is_empty()).await;
    deploy.report(40, "Building", JobStatus::Running).await;
    wait_for(&app, |status| status.progress.percent == 40).await;

    // A page that opens halfway starts from there, and listens for more.
    let page = sign_in(&app, MOM).get("/").await;
    let page = serde_json::to_value(page.assert_inertia().page()).unwrap();
    let expected = json!({
        "commit_sha": head(&app).await,
        "percent": 40,
        "message": "Building",
        "status": "running",
    });
    assert_eq!(page["props"]["deploy"], expected);
    assert_eq!(
        page["liveProps"]["deploy"]["listeners"],
        json!([{
            "channel": { "name": "deploys", "type": "private" },
            "events": ["DeployUpdated"],
        }])
    );

    deploy.report(100, "Done", JobStatus::Succeeded).await;
    wait_for(&app, |status| status.progress.percent == 100).await;
    for _ in 0..100 {
        if broadcasts.broadcasted::<DeployUpdated>().len() == 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let sent = broadcasts.broadcasted::<DeployUpdated>();
    let values: Vec<_> = sent
        .iter()
        .map(|event| &event.payload["__inertia"]["props"]["deploy"])
        .collect();
    assert_eq!(values[0], &expected);
    assert_eq!(values[1]["status"], "succeeded");
    assert_eq!(values.len(), 2);
    assert!(
        sent.iter()
            .all(|event| event.channels == ["private-deploys"])
    );
}

/// Two quick clicks: the first deploy ends, then the newest commit follows.
#[laravel::test(app = create)]
async fn changes_during_a_deploy_are_deployed_after_it(app: Application) {
    let deploy = manual(&app);
    install(&app, "krita").await;
    wait_for(&app, |_| deploy.commits().len() == 1).await;
    install(&app, "anki").await;
    install(&app, "blender").await;
    let newest = head(&app).await;

    deploy.report(100, "Done", JobStatus::Succeeded).await;
    let status = wait_for(&app, |_| deploy.commits().len() == 2).await;
    assert_eq!(deploy.commits()[1], newest);
    assert_eq!(status.commit_sha, newest);
    assert_eq!(status.progress.status, JobStatus::Running);
}

#[laravel::test(app = create)]
async fn a_failed_deploy_keeps_the_change(app: Application) {
    let deploy = manual(&app);
    install(&app, "krita").await;
    wait_for(&app, |_| !deploy.commits().is_empty()).await;
    deploy.crash();
    let status = wait_for(&app, |status| status.progress.status == JobStatus::Failed).await;
    assert_ne!(status.progress.message, "");
    let mom = state(&app).await.apps.users[&id("mom")].clone();
    assert!(mom.add.contains(&package("krita")));

    // The next change is not held up.
    install(&app, "anki").await;
    wait_for(&app, |_| deploy.commits().len() == 2).await;
}

#[laravel::test(app = create)]
async fn only_users_with_access_can_listen(app: Application) {
    let listen = async |email: &str, channel: &str| {
        let body = json!({ "socket_id": "1.1", "channel_name": channel });
        let user = sign_in(&app, email);
        user.send("POST", "/broadcasting/auth", body).await
    };
    let granted = listen(MOM, "private-deploys").await;
    granted.assert_ok();
    let grant = failure(&granted);
    assert!(grant["auth"].as_str().unwrap().starts_with("test-key:"));
    listen(MOM, "private-other").await.assert_status(403);

    disable_desktop(&app).await;
    listen(BROTHER, "private-deploys").await.assert_status(403);
}
