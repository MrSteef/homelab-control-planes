//! Changes reach the devices, and open pages can follow that.

use std::{sync::Arc, time::Duration};

use app_store::services::{DeployStatus, Deployments};
use homelab_adapters::{DeployAdapter, progress::JobStatus};
use laravel::testing::prelude::*;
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
async fn open_pages_can_ask_how_far_a_deploy_is(app: Application) {
    let deploy = manual(&app);
    let mom = sign_in(&app, MOM);
    let progress = async || {
        let response = mom.get_json("/deploy").await;
        response.assert_ok();
        json_of(&response)
    };
    assert_eq!(progress().await, Value::Null);

    install(&app, "krita").await;
    wait_for(&app, |_| !deploy.commits().is_empty()).await;
    deploy.report(40, "Building", JobStatus::Running).await;
    wait_for(&app, |status| status.progress.percent == 40).await;
    let expected = json!({
        "commit_sha": head(&app).await,
        "percent": 40,
        "message": "Building",
        "status": "running",
    });
    assert_eq!(progress().await, expected);
    // A page that opens halfway starts from there.
    assert_eq!(props(&mom.get("/").await)["deploy"], expected);

    deploy.report(100, "Done", JobStatus::Succeeded).await;
    wait_for(&app, |status| status.progress.percent == 100).await;
    assert_eq!(progress().await["status"], "succeeded");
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
