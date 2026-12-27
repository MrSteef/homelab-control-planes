//! The activity log.

use homelab_state_core::EntityKey;
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

async fn change_theme(app: &Application, by: &str, user: &str, theme: &str) {
    let entity = EntityKey::SettingsUser(id(user));
    let body = json!({ "etag": etag(app, entity).await, "overrides": { "theme": theme } });
    sign_in(app, by)
        .send("PUT", &format!("/settings/{user}"), body)
        .await
        .assert_redirect();
}

/// Reads the props the way a visit within the app does.
async fn entries(app: &Application, email: &str, path: &str) -> Vec<Value> {
    let page = sign_in(app, email).get(path).await;
    let props = props(&page);
    props["entries"].as_array().unwrap().clone()
}

fn summaries(entries: &[Value]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| entry["summary"].as_str().unwrap())
        .collect()
}

#[laravel::test(app = create)]
async fn non_admins_see_their_own_entries_without_ip_addresses(app: Application) {
    change_theme(&app, MOM, "mom", "dark").await;
    change_theme(&app, ADMIN, "mom", "light").await;
    change_theme(&app, ADMIN, "brother", "light").await;

    let own = entries(&app, MOM, "/activity").await;
    assert_eq!(
        summaries(&own),
        [
            "Change settings of Mom: theme",
            "Change own settings: theme"
        ]
    );
    for entry in &own {
        assert_eq!(entry["targets"], json!(["user:mom"]));
        assert!(entry.get("client_ip").is_none());
    }
    let page = sign_in(&app, MOM).get("/activity").await.text();
    assert!(!page.contains("203.0.113.9"));
    assert!(!page.contains("Brother"));

    // A filter cannot widen what is visible.
    let others = entries(&app, MOM, "/activity?target=user:brother").await;
    assert_eq!(others, Vec::<Value>::new());

    let all = entries(&app, ADMIN, "/activity").await;
    assert_eq!(all.len(), 4);
    assert_eq!(all[0]["client_ip"], "203.0.113.9");
}

#[laravel::test(app = create)]
async fn diffs_are_limited_in_the_same_way(app: Application) {
    change_theme(&app, ADMIN, "brother", "light").await;
    let sha = entries(&app, ADMIN, "/activity").await[0]["sha"].clone();
    let path = format!("/activity/{}", sha.as_str().unwrap());
    sign_in(&app, MOM).get(&path).await.assert_not_found();
    sign_in(&app, BROTHER).get(&path).await.assert_ok();
    let diff = sign_in(&app, ADMIN).get(&path).await;
    diff.assert_ok();
    let diff: Value = serde_json::from_str(&diff.text()).unwrap();
    assert_eq!(diff[0]["file"], "data/settings.json");
}

#[laravel::test(app = create)]
async fn admins_can_filter_and_page(app: Application) {
    for theme in ["dark", "light"].iter().cycle().take(26) {
        change_theme(&app, MOM, "mom", theme).await;
    }
    change_theme(&app, ADMIN, "stefan", "light").await;
    let filtered = entries(&app, ADMIN, "/activity?target=user:stefan").await;
    assert_eq!(summaries(&filtered).len(), 1);
    assert_eq!(entries(&app, ADMIN, "/activity?by=mom").await.len(), 25);
    assert_eq!(
        entries(&app, ADMIN, "/activity?by=mom&page=2").await.len(),
        1
    );
    sign_in(&app, ADMIN)
        .get("/activity?by=mom")
        .await
        .assert_inertia()
        .equals("has_more", true);
}

#[laravel::test(app = create)]
async fn admins_can_revert_and_see_why_it_is_impossible(app: Application) {
    change_theme(&app, MOM, "mom", "dark").await;
    let first = entries(&app, ADMIN, "/activity").await[0].clone();
    let path = format!("/admin/revert/{}", first["sha"].as_str().unwrap());
    let admin = sign_in(&app, ADMIN);
    admin.send("POST", &path, json!({})).await.assert_redirect();
    let theme = state(&app).await.settings.users[&id("mom")].overrides.theme;
    assert_eq!(serde_json::to_value(theme).unwrap(), "system");
    let commit = last_commit(&app).await;
    assert!(commit.starts_with("Undo \"Change own settings: theme\"\n"));
    assert!(commit.contains("Target-Entity: user:mom"));

    // The same line changed again since.
    change_theme(&app, MOM, "mom", "light").await;
    let refused = admin.send("POST", &path, json!({})).await;
    refused.assert_status(409);
    let answer: Value = serde_json::from_str(&refused.text()).unwrap();
    assert_ne!(answer["message"], "");
}
