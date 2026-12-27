//! Settings profiles: the three ways to change one, and the deviations.

use homelab_state_core::{EntityKey, model::SettingsUser};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

/// Changes the theme and text size of the profile of Mom, who chose a theme
/// herself.
async fn edit_profile(app: &Application, mode: &str) -> SettingsUser {
    let entity = EntityKey::SettingsProfile(id("large-text"));
    let body = json!({
        "etag": etag(app, entity).await,
        "display_name": "Large Text",
        "values": {
            "theme": "dark",
            "ui_scale": 1.75,
            "browser": "chromium",
            "language": "nl_NL",
            "keyboard_layout": "us-intl",
            "timezone": "Europe/Amsterdam",
        },
        "mode": mode,
    });
    sign_in(app, ADMIN)
        .send("PUT", "/admin/profiles/large-text", body)
        .await
        .assert_redirect();
    let settings = state(app).await.settings;
    assert!((settings.profiles[&id("large-text")].values.ui_scale - 1.75).abs() < f64::EPSILON);
    settings.users[&id("mom")].clone()
}

fn entry(user: &SettingsUser) -> (Value, Value) {
    let base = serde_json::to_value(&user.base).unwrap();
    let overrides = serde_json::to_value(&user.overrides).unwrap();
    (json!([base["theme"], base["ui_scale"]]), overrides)
}

#[laravel::test(app = create)]
async fn profile_only_leaves_existing_users_alone(app: Application) {
    let mom = edit_profile(&app, "profile_only").await;
    assert_eq!(
        entry(&mom),
        (json!(["light", 1.25]), json!({ "theme": "system" }))
    );
    assert!(!last_commit(&app).await.contains("Target-Entity: user:mom"));
}

/// Brother has no entry, so he follows the default profile. He gets an entry
/// with what he had. Nothing changes for him, so his activity log stays empty.
#[laravel::test(app = create)]
async fn profile_only_does_not_name_users_who_keep_what_they_had(app: Application) {
    let mut values =
        serde_json::to_value(&state(&app).await.settings.profiles[&id("family")].values).unwrap();
    let before = values.clone();
    values["ui_scale"] = 1.5.into();
    let body = json!({
        "etag": etag(&app, EntityKey::SettingsProfile(id("family"))).await,
        "display_name": "Family Standard",
        "values": values,
        "mode": "profile_only",
    });
    sign_in(&app, ADMIN)
        .send("PUT", "/admin/profiles/family", body)
        .await
        .assert_redirect();
    let brother = state(&app).await.settings.users[&id("brother")].clone();
    assert_eq!(serde_json::to_value(&brother.base).unwrap(), before);
    let commit = last_commit(&app).await;
    assert_eq!(targets(&commit), ["settings-profile:family"]);
}

#[laravel::test(app = create)]
async fn sync_base_keeps_the_choices_of_users(app: Application) {
    let mom = edit_profile(&app, "sync_base").await;
    assert_eq!(
        entry(&mom),
        (json!(["dark", 1.75]), json!({ "theme": "system" }))
    );
    assert!(last_commit(&app).await.contains("Target-Entity: user:mom"));
}

#[laravel::test(app = create)]
async fn force_sync_drops_the_choices_of_users(app: Application) {
    let mom = edit_profile(&app, "force_sync").await;
    assert_eq!(entry(&mom), (json!(["dark", 1.75]), json!({})));
}

#[laravel::test(app = create)]
async fn an_outdated_profile_is_a_conflict(app: Application) {
    let outdated = etag(&app, EntityKey::SettingsProfile(id("family"))).await;
    let edit = |name: &str| {
        json!({
            "etag": outdated,
            "display_name": name,
            "values": {
                "theme": "dark",
                "ui_scale": 1.0,
                "browser": "firefox",
                "language": "nl_NL",
                "keyboard_layout": "us",
                "timezone": "Europe/Amsterdam",
            },
            "mode": "sync_base",
        })
    };
    let admin = sign_in(&app, ADMIN);
    // Another profile is another entity.
    edit_profile(&app, "sync_base").await;
    admin
        .send("PUT", "/admin/profiles/family", edit("Everyone"))
        .await
        .assert_redirect();
    admin
        .send("PUT", "/admin/profiles/family", edit("Nobody"))
        .await
        .assert_status(409);
    let profiles = state(&app).await.settings.profiles;
    assert_eq!(profiles[&id("family")].display_name, "Everyone");
}

async fn statuses(app: &Application) -> Value {
    let page = sign_in(app, ADMIN).get("/admin/profiles").await;
    let props = props(&page);
    let users = props["profiles"][1]["users"].clone();
    assert_eq!(users[0]["id"], "mom");
    users[0]["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|setting| {
            (
                setting["key"].as_str().unwrap().to_owned(),
                setting["status"].clone(),
            )
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

#[laravel::test(app = create)]
async fn deviations_can_be_synced_one_by_one(app: Application) {
    let before = statuses(&app).await;
    assert_eq!(before["theme"], "user_override");
    assert_eq!(before["ui_scale"], "outdated_default");
    assert_eq!(before["browser"], "in_sync");

    let entity = EntityKey::SettingsUser(id("mom"));
    let body = json!({ "etag": etag(&app, entity).await, "key": "ui_scale" });
    let path = "/admin/profiles/large-text/users/mom/sync";
    sign_in(&app, ADMIN)
        .send("POST", path, body)
        .await
        .assert_redirect();
    let after = statuses(&app).await;
    assert_eq!(after["theme"], "user_override");
    assert_eq!(after["ui_scale"], "in_sync");
}

#[laravel::test(app = create)]
async fn a_user_can_move_to_another_profile(app: Application) {
    let entity = EntityKey::SettingsUser(id("mom"));
    let body = json!({ "etag": etag(&app, entity).await });
    sign_in(&app, ADMIN)
        .send("POST", "/admin/profiles/family/users/mom", body)
        .await
        .assert_redirect();
    let mom = state(&app).await.settings.users[&id("mom")].clone();
    assert_eq!(mom.profile, id("family"));
    assert_eq!(
        entry(&mom),
        (json!(["dark", 1.0]), json!({ "theme": "system" }))
    );
}

#[laravel::test(app = create)]
async fn a_profile_in_use_cannot_be_deleted(app: Application) {
    let entity = EntityKey::SettingsProfile(id("large-text"));
    let body = json!({ "etag": etag(&app, entity).await });
    sign_in(&app, ADMIN)
        .send("DELETE", "/admin/profiles/large-text", body)
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn another_profile_can_become_the_default(app: Application) {
    let body = json!({
        "etag": etag(&app, EntityKey::SettingsDefault).await,
        "profile": "large-text",
    });
    sign_in(&app, ADMIN)
        .send("PUT", "/admin/default-profile", body)
        .await
        .assert_redirect();
    assert_eq!(state(&app).await.settings.default_profile, id("large-text"));
    // He has no entry of his own.
    let commit = last_commit(&app).await;
    assert!(commit.contains("Target-Entity: user:brother"));
}
