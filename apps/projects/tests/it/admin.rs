//! Admins: all projects, new ones, deleting, and Cloudflare.

use std::sync::{Arc, atomic::Ordering};

use homelab_adapters::{CloudflareAdapter, progress::JobStatus};
use laravel::testing::{TestResponse, prelude::*};
use serde_json::{Value, json};

use crate::support::*;

fn git_app() -> Value {
    json!({
        "display_name": "Chore Wheel",
        "description": "Whose turn is it?",
        "owner": "brother",
        "kind": "git_app",
        "repo": {
            "mode": "forgejo_primary",
            "repo": "brother/chore-wheel",
            "github_push_mirror": null,
        },
        "staging": { "state": "initial" },
        "production": {
            "state": "enabled",
            "branch": "main",
            "domains": { "canonical": "chores.family.com", "additional": ["chores.me.com"] },
            "exposure": {
                "type": "cloudflare_protected",
                "allowed_groups": ["family"],
                "allowed_users": [],
            },
        },
        "ecosystem_roles": ["boss"],
        "internal_bindings": {
            "mail_service": "mom",
            "llm_access": false,
            "persistent_data": true,
        },
    })
}

/// Without `protect_wp_admin`.
fn website() -> Value {
    json!({
        "display_name": "Book Club",
        "description": "",
        "owner": "mom",
        "kind": "wordpress",
        "php_version": "8.3",
        "staging": {
            "state": "disabled",
            "domains": { "canonical": "books-staging.family.com", "additional": [] },
            "exposure": { "type": "internal_only", "allowed_groups": [], "allowed_users": ["mom"] },
        },
        "production": {
            "state": "enabled",
            "domains": { "canonical": "books.family.com", "additional": [] },
            "exposure": { "type": "cloudflare_public" },
        },
    })
}

async fn add(app: &Application, id: &str, project: Value) -> TestResponse {
    let body = json!({ "id": id, "project": project });
    sign_in(app, ADMIN)
        .send("POST", "/admin/projects", body)
        .await
}

/// Waits for the background sync and returns its last result.
async fn synced(app: &Application) -> Value {
    for _ in 0..200 {
        let status = props(&sign_in(app, ADMIN).get("/").await)["cloudflare"].clone();
        if status["is_running"] == false && !status["last"].is_null() {
            return status["last"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the sync did not finish");
}

#[laravel::test(app = create)]
async fn admins_filter_the_dashboard(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let own = vec![DASHBOARD, MAIL];
    let others = vec![RECIPES, STATS, BLOG];
    for (path, show, expected) in [
        ("/", "mine", own.clone()),
        ("/?show=mine", "mine", own),
        ("/?show=others", "others", others),
        (
            "/?show=all",
            "all",
            vec![RECIPES, STATS, DASHBOARD, MAIL, BLOG],
        ),
        ("/?show=nonsense", "mine", vec![DASHBOARD, MAIL]),
    ] {
        let page = props(&admin.get(path).await);
        let projects = page["projects"].as_array().unwrap();
        let ids: Vec<_> = projects.iter().map(|p| p["id"].clone()).collect();
        assert_eq!(json!(ids), json!(expected), "{path}");
        assert_eq!(page["show"], show);
        assert_eq!(page["cloudflare"]["is_dry_run"], true);
    }
}

#[laravel::test(app = create)]
async fn a_git_app_can_be_added(app: Application) {
    let page = props(&sign_in(&app, ADMIN).get("/admin/new").await);
    let choices = &page["choices"]["admin"];
    assert_eq!(choices["owners"], json!(["brother", "mom", "stefan"]));
    assert_eq!(choices["mail_users"], json!(["brother", "mom", "stefan"]));

    let response = add(&app, "chore-wheel", git_app()).await;
    let location = response.header("location").unwrap().to_owned();
    assert!(location.ends_with("/projects/chore-wheel"), "{location}");
    assert_eq!(form(&app, "chore-wheel").await["project"], git_app());
    let commit = last_commit(&app).await;
    assert!(commit.starts_with("Add project Chore Wheel\n"));
    assert_eq!(targets(&commit), ["project:chore-wheel", "user:brother"]);

    // The owner has it right away, and the server knows about it.
    let ended = finished(&app, BROTHER, "chore-wheel").await;
    assert_eq!(
        (&ended["kind"], &ended["status"]),
        (&json!("provision"), &json!("succeeded"))
    );
    let page = props(&sign_in(&app, BROTHER).get("/projects/chore-wheel").await);
    assert!(page["status"]["mirror_synced_at"].is_i64());
    assert!(page["status"]["deployments"]["production"]["commit_sha"].is_string());
    assert_eq!(synced(&app).await["error"], Value::Null);
}

#[laravel::test(app = create)]
async fn a_new_website_protects_its_login_by_default(app: Application) {
    add(&app, "book-club", website()).await.assert_redirect();
    let saved = form(&app, "book-club").await["project"].clone();
    let mut expected = website();
    expected["protect_wp_admin"] = true.into();
    assert_eq!(saved, expected);

    let mut open = website();
    open["protect_wp_admin"] = false.into();
    open["production"] = json!({ "state": "initial" });
    open["staging"] = json!({ "state": "initial" });
    add(&app, "open-club", open).await.assert_redirect();
    let saved = form(&app, "open-club").await["project"].clone();
    assert_eq!(saved["protect_wp_admin"], false);
}

#[laravel::test(app = create)]
async fn new_projects_have_to_fit_in_with_everything_else(app: Application) {
    add_aunt(&app).await;
    let before = head(&app).await;
    let cases: [Case; 10] = [
        // game-stats is off, but keeps its domain.
        ("game-stats.family.com is already used", |project| {
            project["production"]["domains"]["canonical"] = "game-stats.family.com".into();
        }),
        ("garden.family.com is already used", |project| {
            project["production"]["domains"]["additional"] = json!(["garden.family.com"]);
        }),
        ("photos.family.com is already used", |project| {
            project["production"]["domains"]["canonical"] = "photos.family.com".into();
        }),
        ("not in any configured zone", |project| {
            project["production"]["domains"]["canonical"] = "chores.example.com".into();
        }),
        ("more than one level below", |project| {
            project["production"]["domains"]["canonical"] = "a.chores.family.com".into();
        }),
        ("owner does not have the projects feature", |project| {
            project["owner"] = "aunt".into();
        }),
        ("user nobody does not exist", |project| {
            project["owner"] = "nobody".into();
        }),
        ("does not have the email_sync feature", |project| {
            project["internal_bindings"]["mail_service"] = "aunt".into();
        }),
        ("group strangers does not exist", |project| {
            project["production"]["exposure"]["allowed_groups"] = json!(["strangers"]);
        }),
        ("user nobody does not exist", |project| {
            project["production"]["exposure"]["allowed_users"] = json!(["nobody"]);
        }),
    ];
    for (expected, change) in cases {
        let mut project = git_app();
        change(&mut project);
        let response = add(&app, "chore-wheel", project).await;
        assert_eq!(response.status(), 422, "{expected}");
        let details = json_of(&response)["details"].to_string();
        assert!(details.contains(expected), "{expected}: {details}");
    }
    for taken in ["mail-guard", "admin", "No ID"] {
        let response = add(&app, taken, git_app()).await;
        assert_eq!(response.status(), 422, "{taken}");
    }
    assert_eq!(head(&app).await, before);

    // Deeper names are fine where Cloudflare is not involved.
    let mut project = git_app();
    project["production"]["domains"] =
        json!({ "canonical": "a.chores.family.com", "additional": [] });
    project["production"]["exposure"]["type"] = "internal_only".into();
    add(&app, "chore-wheel", project).await.assert_redirect();
}

#[laravel::test(app = create)]
async fn an_app_with_users_in_its_roles_cannot_be_deleted(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let delete = async |project: &str| {
        let body = json!({ "etag": form(&app, project).await["etag"] });
        let path = format!("/admin/projects/{project}");
        admin.send("DELETE", &path, body).await
    };
    let before = head(&app).await;
    let refused = delete(DASHBOARD).await;
    refused.assert_status(422);
    let message = json_of(&refused)["message"].clone();
    assert_eq!(
        message,
        "project:home-dashboard is still in use by user:mom, user:stefan"
    );
    assert_eq!(head(&app).await, before);

    edit(&app, |state| {
        for user in state.access.users.values_mut() {
            user.ecosystem_roles.clear();
        }
    })
    .await;
    delete(DASHBOARD).await.assert_redirect();
    let commit = last_commit(&app).await;
    assert_eq!(targets(&commit), ["project:home-dashboard", "user:stefan"]);
    delete(BLOG).await.assert_redirect();
    let projects = state(&app).await.projects.projects;
    assert!(!projects.contains_key(&id(DASHBOARD)) && !projects.contains_key(&id(BLOG)));
}

#[laravel::test(app = create)]
async fn deleting_needs_the_newest_version_and_no_running_job(app: Application) {
    let provisioner = ManualProvisioner::install(&app);
    let admin = sign_in(&app, ADMIN);
    let path = "/admin/projects/moms-garden-blog";
    let outdated = json!({ "etag": form(&app, BLOG).await["etag"] });
    let changed = save(&app, MOM, BLOG, |p| p["description"] = "New".into()).await;
    changed.assert_redirect();
    wait_for_start(&provisioner, 1).await;

    let newest = json!({ "etag": form(&app, BLOG).await["etag"] });
    let busy = admin.send("DELETE", path, newest.clone()).await;
    busy.assert_status(422);
    provisioner
        .report(BLOG, 100, "Done", JobStatus::Succeeded)
        .await;
    finished(&app, ADMIN, BLOG).await;
    admin
        .send("DELETE", path, outdated)
        .await
        .assert_status(409);
    admin.send("DELETE", path, newest).await.assert_redirect();
}

#[laravel::test(app = create)]
async fn projects_are_saved_while_cloudflare_is_unreachable(app: Application) {
    let cloudflare = Arc::new(OfflineCloudflare::default());
    app.swap_as::<dyn CloudflareAdapter>(cloudflare.clone());
    add(&app, "book-club", website()).await.assert_redirect();
    assert!(
        last_commit(&app)
            .await
            .starts_with("Add project Book Club\n")
    );
    assert_eq!(synced(&app).await["error"], "Cloudflare: cannot connect");
    assert_eq!(cloudflare.attempts.load(Ordering::Relaxed), 1);
    let ended = finished(&app, MOM, "book-club").await;
    assert_eq!(ended["status"], "succeeded");

    // Trying again is up to the admin.
    let admin = sign_in(&app, ADMIN);
    admin
        .send("POST", "/admin/cloudflare/sync", json!({}))
        .await
        .assert_redirect();
    synced(&app).await;
    assert_eq!(cloudflare.attempts.load(Ordering::Relaxed), 2);
    let plan = admin.get_json("/admin/cloudflare/plan").await;
    plan.assert_status(502);
}

#[laravel::test(app = create)]
async fn a_sync_can_be_previewed(app: Application) {
    add(&app, "book-club", website()).await.assert_redirect();
    let plan = sign_in(&app, ADMIN)
        .get_json("/admin/cloudflare/plan")
        .await;
    plan.assert_ok();
    let plan = json_of(&plan)["changes"].to_string();
    assert!(plan.contains("homelab: book-club production wp-admin"));
    assert!(plan.contains("books.family.com"));
    // It is off.
    assert!(!plan.contains("books-staging.family.com"));
}
