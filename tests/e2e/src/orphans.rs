//! What a deleted user leaves behind in the files of other apps.

use std::path::Path;

use homelab_state_core::EntityKey;
use serde_json::json;

use crate::{household::*, processes::App};

#[tokio::test(flavor = "multi_thread")]
async fn leftovers_of_a_deleted_user_are_harmless_until_they_are_pruned() {
    let household = Household::with(&[App::Settings, App::Store, App::Projects]).await;
    let settings = household.browser(App::Settings, STEFAN);
    let store = household.browser(App::Store, STEFAN);
    let projects = household.browser(App::Projects, STEFAN);
    for project in ["family-recipes", "moms-garden-blog"] {
        let mut form = project_form(&household, project).await;
        form["project"]["owner"] = "stefan".into();
        let path = format!("/projects/{project}");
        projects.put(&path, form).await.assert_saved();
    }

    let before = household.state().await;
    let etag = household.etag(EntityKey::User(id("mom"))).await;
    let body = json!({ "etag": etag });
    settings
        .delete("/admin/users/mom", body)
        .await
        .assert_saved();

    // Only `access.json` changed.
    let state = household.state().await;
    assert!(!state.access.users.contains_key(&id("mom")));
    assert_eq!(state.settings, before.settings);
    assert_eq!(state.apps, before.apps);
    assert!(state.settings.users.contains_key(&id("mom")));
    assert!(state.apps.users.contains_key(&id("mom")));
    household.assert_healthy().await;

    // Every page that reads those files still works, and so do changes.
    for path in ["/", "/admin/profiles", "/admin/users", "/activity"] {
        settings.visit(path).await.props();
    }
    for path in ["/", "/admin/profiles"] {
        store.visit(path).await.props();
    }
    let etag = household.etag(EntityKey::SettingsUser(id("brother"))).await;
    let body = json!({ "etag": etag, "overrides": { "theme": "light" } });
    settings.put("/settings/brother", body).await.assert_saved();
    let brother = household.browser(App::Store, BROTHER);
    brother
        .put("/users/brother/packages/krita", json!({}))
        .await
        .assert_saved();
    // But not as or for the deleted user.
    for app in App::WEB {
        if household.processes.contains_key(&app) {
            assert_eq!(household.browser(app, MOM).visit("/").await.status, 403);
        }
    }
    let answer = store.put("/users/mom/packages/krita", json!({})).await;
    assert_eq!(answer.status, 404);

    let users = settings.visit("/admin/users").await;
    assert_eq!(users.props()["orphans"], json!(["mom"]));
    let before = household.state().await;
    let start = household.head();
    settings
        .post("/admin/orphans/prune", json!({}))
        .await
        .assert_saved();

    let state = household.state().await;
    assert!(!state.settings.users.contains_key(&id("mom")));
    assert!(!state.apps.users.contains_key(&id("mom")));
    // Everybody else keeps what they had.
    assert_eq!(state.settings.users.len(), before.settings.users.len() - 1);
    assert_eq!(state.apps.users.len(), before.apps.users.len() - 1);
    let commits = household.commits_since(&start);
    assert_eq!(commits.len(), 1);
    let files = ["data/apps.json", "data/settings.json"].map(Path::new);
    assert_eq!(commits[0].files, files);
    commits[0].assert_audited(App::Settings, "stefan");
    assert_eq!(commits[0].trailer("Target-Entity"), ["user:mom"]);
    let users = settings.visit("/admin/users").await;
    assert_eq!(users.props()["orphans"], json!([]));

    // Nothing is left to prune, so there is nothing to commit.
    settings
        .post("/admin/orphans/prune", json!({}))
        .await
        .assert_saved();
    assert_eq!(household.commits_since(&start).len(), 1);
    household.assert_healthy().await;
}
