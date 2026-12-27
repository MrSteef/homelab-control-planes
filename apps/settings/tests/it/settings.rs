//! My Settings.

use homelab_state_core::EntityKey;
use laravel::testing::prelude::*;
use serde_json::json;

use crate::support::*;

#[laravel::test(app = create)]
async fn users_see_their_own_settings(app: Application) {
    sign_in(&app, MOM)
        .get("/")
        .await
        .assert_ok()
        .assert_inertia()
        .component("Settings")
        .equals("subject.id", "mom")
        .equals("profile", "Large Text")
        .equals("base.theme", "light")
        .equals("overrides", json!({ "theme": "system" }))
        .missing("users")
        .missing("cloudflare");
}

#[laravel::test(app = create)]
async fn a_user_without_an_entry_follows_the_default_profile(app: Application) {
    sign_in(&app, BROTHER)
        .get("/")
        .await
        .assert_inertia()
        .equals("profile", "Family Standard")
        .equals("overrides", json!({}));
}

#[laravel::test(app = create)]
async fn a_reset_override_is_left_out_of_the_file(app: Application) {
    let mom = sign_in(&app, MOM);
    let entity = EntityKey::SettingsUser(id("mom"));
    let body = json!({
        "etag": etag(&app, entity.clone()).await,
        "overrides": { "ui_scale": 1.5, "theme": null },
    });
    mom.send("PUT", "/settings/mom", body)
        .await
        .assert_redirect();

    let saved = state(&app).await.settings;
    assert_eq!(
        serde_json::to_value(&saved.users[&id("mom")].overrides).unwrap(),
        json!({ "ui_scale": 1.5 })
    );
    let commit = last_commit(&app).await;
    for line in [
        "Change own settings: theme, text size",
        "Target-Entity: user:mom",
        "Initiated-By: mom",
        "Origin-Host: settings.family.com",
        "Client-Device: Firefox on Linux",
        "Client-IP: 203.0.113.9",
    ] {
        assert!(commit.contains(line), "{line:?} is not in:\n{commit}");
    }
}

#[laravel::test(app = create)]
async fn an_outdated_page_cannot_overwrite_a_newer_change(app: Application) {
    let mom = sign_in(&app, MOM);
    let entity = EntityKey::SettingsUser(id("mom"));
    let outdated = etag(&app, entity).await;
    let body = |theme: &str| json!({ "etag": outdated, "overrides": { "theme": theme } });
    mom.send("PUT", "/settings/mom", body("dark"))
        .await
        .assert_redirect();

    let refused = mom.send("PUT", "/settings/mom", body("light")).await;
    refused.assert_status(409);
    let answer: serde_json::Value = serde_json::from_str(&refused.text()).unwrap();
    assert_eq!(answer["is_conflict"], true);

    // Someone else's entry did not change, so it does not conflict.
    let entity = EntityKey::SettingsUser(id("stefan"));
    let body = json!({ "etag": etag(&app, entity).await, "overrides": {} });
    sign_in(&app, ADMIN)
        .send("PUT", "/settings/stefan", body)
        .await
        .assert_redirect();
}

#[laravel::test(app = create)]
async fn only_admins_reach_the_settings_of_others(app: Application) {
    let brother = sign_in(&app, BROTHER);
    brother.get("/?user=mom").await.assert_forbidden();
    let entity = EntityKey::SettingsUser(id("mom"));
    let body = json!({ "etag": etag(&app, entity).await, "overrides": {} });
    brother
        .send("PUT", "/settings/mom", body.clone())
        .await
        .assert_forbidden();

    let admin = sign_in(&app, ADMIN);
    admin
        .get("/?user=mom")
        .await
        .assert_inertia()
        .equals("subject.id", "mom")
        .has_count("users", 4);
    admin
        .send("PUT", "/settings/mom", body)
        .await
        .assert_redirect();
    assert!(
        last_commit(&app)
            .await
            .starts_with("Change settings of Mom: theme\n")
    );
}

#[laravel::test(app = create)]
async fn invalid_values_are_explained(app: Application) {
    let entity = EntityKey::SettingsUser(id("mom"));
    let body = json!({
        "etag": etag(&app, entity).await,
        "overrides": { "ui_scale": 40.0 },
    });
    let refused = sign_in(&app, MOM).send("PUT", "/settings/mom", body).await;
    refused.assert_status(422);
    let answer: serde_json::Value = serde_json::from_str(&refused.text()).unwrap();
    assert_eq!(answer["details"].as_array().unwrap().len(), 1, "{answer}");
}

#[laravel::test(app = create)]
async fn the_device_menu_works_without_the_presence_service(app: Application) {
    let response = sign_in(&app, MOM).get("/devices").await;
    response.assert_ok();
    let answer: serde_json::Value = serde_json::from_str(&response.text()).unwrap();
    assert!(answer["devices"].is_null());
    assert!(answer["deployed_commit_sha"].is_string());
}
