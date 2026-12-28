//! Rules that span files which belong to different apps.

use homelab_state_core::EntityKey;
use serde_json::{Value, json};

use crate::{household::*, processes::App};

#[tokio::test(flavor = "multi_thread")]
async fn owners_of_projects_cannot_be_disabled_or_deleted() {
    let household = Household::with(&[App::Settings, App::Projects]).await;
    let settings = household.browser(App::Settings, STEFAN);
    let projects = household.browser(App::Projects, STEFAN);
    let start = household.head();
    let path = "/admin/users/mom";
    let owned = ["project:family-recipes", "project:moms-garden-blog"];

    let form = user_form(&household, "mom").await;
    let deletion = json!({ "etag": form["etag"] });
    settings.delete(path, deletion).await.assert_refused(&owned);
    let mut disabled = form.clone();
    disabled["user"]["enabled"] = false.into();
    settings.put(path, disabled).await.assert_refused(&owned);
    let mut without_projects = form;
    without_projects["user"]["features"]["projects"] = false.into();
    let refused = settings.put(path, without_projects).await;
    refused.assert_refused(&["family-recipes", "moms-garden-blog"]);
    assert_eq!(household.head(), start);

    // The other app gives them to somebody else.
    for project in ["family-recipes", "moms-garden-blog"] {
        let mut form = project_form(&household, project).await;
        form["project"]["owner"] = "stefan".into();
        let path = format!("/projects/{project}");
        projects.put(&path, form).await.assert_saved();
    }
    let mut disabled = user_form(&household, "mom").await;
    disabled["user"]["enabled"] = false.into();
    settings.put(path, disabled).await.assert_saved();
    // Everywhere at once, also with a token that is still valid.
    for app in [App::Settings, App::Projects] {
        assert_eq!(household.browser(app, MOM).visit("/").await.status, 403);
    }
    let etag = household.etag(EntityKey::User(id("mom"))).await;
    settings
        .delete(path, json!({ "etag": etag }))
        .await
        .assert_saved();
    household.assert_healthy().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_cannot_be_deleted_while_users_have_roles_in_them() {
    let household = Household::with(&[App::Settings, App::Projects]).await;
    let settings = household.browser(App::Settings, STEFAN);
    let projects = household.browser(App::Projects, STEFAN);
    let deletion = async || {
        let etag = household
            .etag(EntityKey::Project(id("home-dashboard")))
            .await;
        let body = json!({ "etag": etag });
        projects
            .delete("/admin/projects/home-dashboard", body)
            .await
    };
    deletion()
        .await
        .assert_refused(&["user:mom", "user:stefan"]);

    // Nor can a role disappear that somebody has.
    let mut form = project_form(&household, "home-dashboard").await;
    form["project"]["ecosystem_roles"] = json!(["viewer"]);
    let refused = projects.put("/projects/home-dashboard", form).await;
    refused.assert_refused(&["editor"]);

    for user in ["mom", "stefan"] {
        deletion().await.assert_refused(&[&format!("user:{user}")]);
        let mut form = user_form(&household, user).await;
        form["user"]["ecosystem_roles"] = json!({});
        let path = format!("/admin/users/{user}");
        settings.put(&path, form).await.assert_saved();
    }
    deletion().await.assert_saved();

    // And now the settings app no longer offers it.
    let mut form = user_form(&household, "mom").await;
    form["user"]["ecosystem_roles"] = json!({ "home-dashboard": ["viewer"] });
    let refused = settings.put("/admin/users/mom", form).await;
    refused.assert_refused(&["home-dashboard"]);
    household.assert_healthy().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hostname_belongs_to_one_service_or_project() {
    let household = Household::with(&[App::Settings, App::Projects]).await;
    let settings = household.browser(App::Settings, STEFAN);
    let projects = household.browser(App::Projects, STEFAN);
    let start = household.head();

    // A service cannot take the hostname of a project. The first one is of a
    // disabled environment, the second one of an enabled one.
    for taken in ["game-stats.family.com", "garden.family.com"] {
        let mut domains = serde_json::to_value(household.state().await.system.domains).unwrap();
        domains["services"]["photos"]["canonical"] = taken.into();
        let etag = household.etag(EntityKey::SystemDomains).await;
        let body = json!({ "etag": etag, "value": domains });
        settings
            .put("/admin/system/domains", body)
            .await
            .assert_refused(&[taken]);
    }

    // Nor the other way around, and disabling the project does not help.
    for state in ["enabled", "disabled"] {
        for taken in [
            "photos.family.com",
            "settings.me.com",
            "game-stats.family.com",
        ] {
            let mut form = project_form(&household, "moms-garden-blog").await;
            let production: &mut Value = &mut form["project"]["production"];
            production["state"] = state.into();
            production["domains"]["canonical"] = taken.into();
            let refused = projects.put("/projects/moms-garden-blog", form).await;
            refused.assert_refused(&[taken]);
        }
    }
    assert_eq!(household.head(), start);

    // Once it is given up in one app, it is free in the other.
    let mut form = project_form(&household, "game-stats").await;
    form["project"]["production"]["domains"]["canonical"] = "scores.family.com".into();
    projects
        .put("/projects/game-stats", form)
        .await
        .assert_saved();
    let mut domains = serde_json::to_value(household.state().await.system.domains).unwrap();
    domains["services"]["photos"]["canonical"] = "game-stats.family.com".into();
    let etag = household.etag(EntityKey::SystemDomains).await;
    let body = json!({ "etag": etag, "value": domains });
    settings
        .put("/admin/system/domains", body)
        .await
        .assert_saved();
    household.assert_healthy().await;
}
