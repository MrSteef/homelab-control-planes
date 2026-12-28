//! Heartbeats, from the device that sends them to the pages that show them.

use homelab_state_core::EntityKey;
use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::{household::*, processes::App};

const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

async fn heartbeat(household: &Household, secret: &str, body: Value) -> StatusCode {
    let url = format!("{}/api/heartbeat", household.url(App::Presence));
    let request = household
        .client()
        .post(url)
        .header("x-presence-secret", secret);
    request.json(&body).send().await.unwrap().status()
}

async fn use_device(household: &Household, user: &str, device: &str) {
    let body = json!({
        "user_id": user,
        "target_type": "device",
        "target_id": device,
        "device_commit_sha": COMMIT,
    });
    assert_eq!(heartbeat(household, PRESENCE_SECRET, body).await, 200);
}

/// The recency in the heatmap for `user` and `target`.
fn cell<'a>(grid: &'a Value, user: &str, target: &str) -> &'a Value {
    let position = |list: &Value, key: &str, value: &str| {
        let found = list
            .as_array()
            .unwrap()
            .iter()
            .position(|item| item[key] == value);
        found.unwrap_or_else(|| panic!("no {value} in {list}"))
    };
    let row = position(&grid["rows"], "user_id", user);
    let column = position(&grid["columns"], "target_id", target);
    &grid["rows"][row]["cells"][column]["recency"]
}

async fn fleet(household: &Household) -> Value {
    let admin = household.browser(App::Settings, STEFAN);
    admin.visit("/admin/fleet").await.props().clone()
}

async fn devices(household: &Household, app: App, email: &str) -> Value {
    let answer = household.browser(app, email).load("/devices").await;
    assert_eq!(answer.status, 200, "{}", answer.body);
    answer.body["devices"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn heartbeats_reach_the_heatmap_and_the_device_menus() {
    let mut household = Household::with(&[App::Presence, App::Settings, App::Store]).await;
    for app in [App::Settings, App::Store] {
        assert_eq!(devices(&household, app, MOM).await, json!([]));
    }
    let wrong = heartbeat(&household, "wrong", json!({})).await;
    assert_eq!(wrong, StatusCode::UNAUTHORIZED);
    use_device(&household, "mom", "chromebook-livingroom").await;
    use_device(&household, "stefan", "desktop-nixos").await;

    let shown = fleet(&household).await;
    assert_eq!(shown["error"], Value::Null);
    let grid = &shown["matrix"]["devices"];
    assert_eq!(cell(grid, "mom", "chromebook-livingroom"), "online");
    assert_eq!(cell(grid, "mom", "desktop-nixos"), "never");
    assert_eq!(cell(grid, "stefan", "desktop-nixos"), "online");
    assert_eq!(cell(grid, "brother", "server"), "never");
    let desktop = &grid["columns"][1];
    assert_eq!(desktop["target_id"], "desktop-nixos");
    assert_eq!(desktop["recency"], "online");
    assert_eq!(desktop["device_commit_sha"], COMMIT);

    // Everybody sees their own devices, in both apps.
    for (email, device, name) in [
        (MOM, "chromebook-livingroom", "Living Room Chromebook"),
        (STEFAN, "desktop-nixos", "Stefan Desktop"),
    ] {
        let found = devices(&household, App::Store, email).await;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["id"], device);
        assert_eq!(found[0]["display_name"], name);
        assert_eq!(found[0]["commit_sha"], COMMIT);
        assert!(found[0]["last_seen_at"].as_i64().unwrap() > 0);
        let found = devices(&household, App::Settings, email).await;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["device_id"], device);
        assert_eq!(found[0]["recency"], "online");
        assert_eq!(found[0]["device_commit_sha"], COMMIT);
    }

    // The apps report their own visitors, in the background.
    household
        .browser(App::Store, BROTHER)
        .visit("/")
        .await
        .props();
    let shown = eventually(
        || fleet(&household),
        |shown| cell(&shown["matrix"]["web_apps"], "brother", "app_store") == "online",
    )
    .await;
    let web_apps = &shown["matrix"]["web_apps"];
    assert_eq!(cell(web_apps, "brother", "settings"), "never");

    // Nothing depends on it.
    household.stop(App::Presence).await;
    let shown = fleet(&household).await;
    assert_eq!(shown["matrix"], Value::Null);
    let error = shown["error"].as_str().unwrap();
    assert!(error.contains("Presence service"), "{error}");
    for app in [App::Settings, App::Store] {
        assert_eq!(devices(&household, app, MOM).await, Value::Null);
        household.browser(app, MOM).visit("/").await.props();
    }
    let mom = household.browser(App::Store, MOM);
    mom.put("/users/mom/packages/krita", json!({}))
        .await
        .assert_saved();
    let etag = household.etag(EntityKey::SettingsUser(id("mom"))).await;
    let mom = household.browser(App::Settings, MOM);
    let body = json!({ "etag": etag, "overrides": { "theme": "dark" } });
    mom.put("/settings/mom", body).await.assert_saved();

    // It remembers everything, and the others find it again by themselves.
    household.start(App::Presence).await;
    let shown = fleet(&household).await;
    assert_eq!(shown["error"], Value::Null);
    let grid = &shown["matrix"]["devices"];
    assert_eq!(cell(grid, "mom", "chromebook-livingroom"), "online");
    let found = devices(&household, App::Store, MOM).await;
    assert_eq!(found[0]["id"], "chromebook-livingroom");
    household.assert_healthy().await;
}
