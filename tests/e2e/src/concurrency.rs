//! Changes at the same moment, from different processes.

use std::path::Path;

use homelab_state_core::{EntityKey, HomelabState, model::PackageName};
use serde_json::json;
use tokio::task::JoinSet;

use crate::{
    household::*,
    processes::{App, Process, binary, free_port},
};

/// Every round changes six different entities in three files at once, twice as
/// each of the three apps. No form was outdated, so nothing may be refused.
#[tokio::test(flavor = "multi_thread")]
async fn unrelated_changes_from_three_apps_never_get_in_each_others_way() {
    const ROUNDS: usize = 6;
    const PACKAGES: [&str; ROUNDS] = [
        "krita",
        "inkscape",
        "blender",
        "audacity",
        "obs-studio",
        "gimp",
    ];

    let household = Household::with(&App::ALL).await;
    let start = household.head();
    for (round, package) in PACKAGES.iter().enumerate() {
        let settings = |user: &'static str, email: &'static str| {
            let browser = household.browser(App::Settings, email);
            let entity = EntityKey::SettingsUser(id(user));
            let household = &household;
            async move {
                let etag = household.etag(entity).await;
                let theme = if round % 2 == 0 { "light" } else { "dark" };
                let body = json!({ "etag": etag, "overrides": { "theme": theme } });
                (browser, format!("/settings/{user}"), body)
            }
        };
        let project = |name: &'static str, email: &'static str| {
            let browser = household.browser(App::Projects, email);
            let household = &household;
            async move {
                let mut form = project_form(household, name).await;
                form["project"]["description"] = format!("Round {round}").into();
                (browser, format!("/projects/{name}"), form)
            }
        };
        let app = |user: &str, email: &str| {
            let browser = household.browser(App::Store, email);
            (
                browser,
                format!("/users/{user}/packages/{package}"),
                json!({}),
            )
        };
        // All forms are open before the first one is sent.
        let changes = [
            settings("mom", MOM).await,
            settings("brother", BROTHER).await,
            // Mom changes her settings and her apps at the same time.
            app("mom", MOM),
            app("stefan", STEFAN),
            project("moms-garden-blog", MOM).await,
            project("mail-guard", STEFAN).await,
        ];
        let (mut requests, mut readers) = (JoinSet::new(), JoinSet::new());
        for (browser, path, body) in changes {
            requests.spawn(async move { browser.put(&path, body).await });
        }
        // Readers take the same lock, and `git log` runs without it.
        for (app, path) in [
            (App::Settings, "/activity"),
            (App::Store, "/admin/profiles"),
            (App::Projects, "/"),
        ] {
            let browser = household.browser(app, STEFAN);
            readers.spawn(async move { browser.visit(path).await });
        }
        while let Some(answer) = requests.join_next().await {
            answer.unwrap().assert_saved();
        }
        while let Some(page) = readers.join_next().await {
            page.unwrap().props();
        }
    }
    household.assert_healthy().await;

    // Nothing was lost.
    let state = household.state().await;
    let last = format!("Round {}", ROUNDS - 1);
    for project in ["moms-garden-blog", "mail-guard"] {
        assert_eq!(state.projects.projects[&id(project)].description, last);
    }
    for user in ["mom", "stefan"] {
        let apps = state.apps.resolve_user(&id(user)).unwrap();
        for package in PACKAGES {
            assert!(apps.add.contains(&PackageName::new(package).unwrap()));
        }
    }

    let commits = household.commits_since(&start);
    // Mom had `gimp` already, and asking for it again changes nothing.
    assert_eq!(commits.len(), ROUNDS * 6 - 1);
    for (app, file, changes) in [
        (App::Settings, "data/settings.json", ROUNDS * 2),
        (App::Store, "data/apps.json", ROUNDS * 2 - 1),
        (App::Projects, "data/projects.json", ROUNDS * 2),
    ] {
        let by_app = commits
            .iter()
            .filter(|commit| commit.files == [Path::new(file)]);
        let by_app: Vec<_> = by_app.collect();
        assert_eq!(by_app.len(), changes, "{file}");
        for commit in by_app {
            assert_made_by_user(commit, app, &state);
        }
    }
}

/// Asserts that somebody changed their own things, and that the audit trail
/// says so.
fn assert_made_by_user(commit: &Commit, app: App, state: &HomelabState) {
    let user = commit.trailer("Initiated-By")[0];
    commit.assert_audited(app, user);
    let author = &state.access.users[&id(user)];
    assert_eq!(
        commit.author,
        format!("{} <{}>", author.display_name, author.email)
    );
    let targets = commit.trailer("Target-Entity");
    assert!(targets.contains(&&*format!("user:{user}")), "{targets:?}");
    if app == App::Projects {
        let project = targets[0].strip_prefix("project:").unwrap();
        assert_eq!(state.projects.projects[&id(project)].owner, id(user));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn of_two_edits_to_the_same_thing_one_is_refused() {
    let mut household = Household::with(&[App::Settings, App::Projects]).await;
    // A second process of the same app, so that only the files are shared.
    let mut variables = household.variables(App::Projects);
    let port = free_port();
    variables.insert("APP_PORT".into(), port.to_string());
    let binary = binary(App::Projects);
    let mut other = Process::spawn(App::Projects, binary, &variables, household.directory());
    other.ready().await.unwrap();
    let start = household.head();

    let owner = household.browser(App::Projects, MOM);
    let admin = household.browser_at(App::Projects, format!("http://127.0.0.1:{port}"), STEFAN);
    for round in 0..5 {
        let form = project_form(&household, "moms-garden-blog").await;
        let described = |by: &str| {
            let mut form = form.clone();
            form["project"]["description"] = format!("{by} {round}").into();
            form
        };
        let path = "/projects/moms-garden-blog";
        let (first, second) = tokio::join!(
            owner.put(path, described("Mom")),
            admin.put(path, described("Stefan")),
        );
        let (saved, refused, winner) = if first.status.is_redirection() {
            (first, second, "Mom")
        } else {
            (second, first, "Stefan")
        };
        saved.assert_saved();
        refused.assert_conflict();
        let blog = &household.state().await.projects.projects[&id("moms-garden-blog")];
        assert_eq!(blog.description, format!("{winner} {round}"));
    }

    // The same for a form of the settings app, with two admin tabs.
    let settings = household.browser(App::Settings, STEFAN);
    let mut forms = [
        user_form(&household, "brother").await,
        user_form(&household, "brother").await,
    ];
    forms[0]["user"]["display_name"] = "Bro".into();
    forms[1]["user"]["display_name"] = "Broer".into();
    let [first, second] = forms;
    let path = "/admin/users/brother";
    let (first, second) = tokio::join!(settings.put(path, first), settings.put(path, second));
    let (saved, refused) = if first.status.is_redirection() {
        (first, second)
    } else {
        (second, first)
    };
    saved.assert_saved();
    refused.assert_conflict();

    assert_eq!(household.commits_since(&start).len(), 6);
    household.processes.insert(App::Projects, other);
    household.assert_healthy().await;
}

/// A form stays valid while other apps change other things about the same user.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_form_survives_changes_by_other_apps() {
    let household = Household::with(&[App::Settings, App::Store, App::Projects]).await;
    let form = user_form(&household, "mom").await;

    let mom = household.browser(App::Store, MOM);
    mom.put("/users/mom/packages/krita", json!({}))
        .await
        .assert_saved();
    let mut project = project_form(&household, "moms-garden-blog").await;
    project["project"]["description"] = "Tulips".into();
    let mom = household.browser(App::Projects, MOM);
    mom.put("/projects/moms-garden-blog", project)
        .await
        .assert_saved();
    let etag = household.etag(EntityKey::SettingsUser(id("mom"))).await;
    let mom = household.browser(App::Settings, MOM);
    let body = json!({ "etag": etag, "overrides": {} });
    mom.put("/settings/mom", body).await.assert_saved();

    let mut form = form;
    form["user"]["display_name"] = "Mama".into();
    let admin = household.browser(App::Settings, STEFAN);
    admin.put("/admin/users/mom", form).await.assert_saved();
    household.assert_healthy().await;
}
