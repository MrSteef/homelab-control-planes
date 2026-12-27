//! Who may reach what.

use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

const ADMIN_ENDPOINTS: [(&str, &str); 5] = [
    ("GET", "/admin/new"),
    ("POST", "/admin/projects"),
    ("DELETE", "/admin/projects/moms-garden-blog"),
    ("GET", "/admin/cloudflare/plan"),
    ("POST", "/admin/cloudflare/sync"),
];

/// Everything below a project, except for its page.
const PROJECT_ENDPOINTS: [(&str, &str); 5] = [
    ("PUT", "/projects/moms-garden-blog"),
    ("PUT", "/projects/moms-garden-blog/staging/state"),
    ("GET", "/projects/moms-garden-blog/jobs"),
    (
        "POST",
        "/projects/moms-garden-blog/jobs/copy-production-to-staging",
    ),
    ("GET", "/projects/moms-garden-blog/snapshots"),
];

/// A body that would be accepted from someone who may do this.
async fn body(app: &Application, method: &str, path: &str) -> Value {
    match (method, path) {
        ("PUT", "/projects/moms-garden-blog") => {
            let mut form = form(app, BLOG).await;
            form["project"]["description"] = "Changed".into();
            form
        }
        ("PUT", _) => json!({ "enabled": false }),
        ("DELETE", _) => json!({ "etag": form(app, BLOG).await["etag"] }),
        _ => json!({}),
    }
}

async fn request(app: &Application, email: &str, method: &str, path: &str) -> u16 {
    let user = sign_in(app, email);
    let response = match method {
        "GET" => user.get_json(path).await,
        _ => user.send(method, path, body(app, method, path).await).await,
    };
    response.status().as_u16()
}

/// Catches a route that is added without a test, or outside the guarded group.
#[test]
fn the_lists_of_endpoints_are_complete() {
    let source = include_str!("../../src/routes.rs");
    let (web, admin) = source.split_once("fn admin(").unwrap();
    let count = |source: &str| {
        ["get(", "post(", "put(", "delete("]
            .iter()
            .map(|method| source.matches(&format!(".{method}")).count())
            .sum::<usize>()
    };
    assert_eq!(count(admin), ADMIN_ENDPOINTS.len());
    // Also the dashboard and the page of a project.
    assert_eq!(count(web), PROJECT_ENDPOINTS.len() + 2);
}

#[laravel::test(app = create)]
async fn without_the_feature_there_is_no_access(app: Application) {
    let aunt = add_aunt(&app).await;
    let before = head(&app).await;
    for path in ["/", "/projects/moms-garden-blog", "/admin/new", "/nothing"] {
        let page = sign_in(&app, aunt).get(path).await;
        page.assert_status(403);
        let page = serde_json::to_value(page.assert_inertia().page()).unwrap();
        assert_eq!(page["component"], "NoAccess", "{path}");
        assert_eq!(page["props"]["cloudflare"], Value::Null);
    }
    for (method, path) in PROJECT_ENDPOINTS.into_iter().chain(ADMIN_ENDPOINTS) {
        let status = request(&app, aunt, method, path).await;
        assert_eq!(status, 403, "{method} {path}");
    }
    assert_eq!(head(&app).await, before);
}

#[laravel::test(app = create)]
async fn the_admin_role_is_enough(app: Application) {
    edit(&app, |state| {
        // An owner needs the feature, so the projects go to Mom.
        for project in state.projects.projects.values_mut() {
            project.owner = id("mom");
        }
        let stefan = state.access.users.get_mut(&id("stefan")).unwrap();
        stefan.features.projects = false;
    })
    .await;
    let admin = sign_in(&app, ADMIN);
    admin.get("/").await.assert_ok();
    let page = admin.get("/projects/moms-garden-blog").await;
    page.assert_ok();
}

#[laravel::test(app = create)]
async fn owners_cannot_reach_the_projects_of_others(app: Application) {
    let before = state(&app).await;
    let brother = sign_in(&app, BROTHER);
    for project in [BLOG, RECIPES, MAIL, DASHBOARD, "does-not-exist"] {
        let page = brother.get(&format!("/projects/{project}")).await;
        assert_eq!(page.status(), 403, "{project}");
    }
    for (method, path) in PROJECT_ENDPOINTS {
        let status = request(&app, BROTHER, method, path).await;
        assert_eq!(status, 403, "{method} {path}");
        // The same request is fine for the owner.
        let status = request(&app, MOM, method, path).await;
        assert!(
            [200, 302, 303].contains(&status),
            "{method} {path}: {status}"
        );
        finished(&app, MOM, BLOG).await;
    }
    let mut after = state(&app).await;
    let blog = id(BLOG);
    let original = before.projects.projects[&blog].clone();
    after.projects.projects.insert(blog, original);
    assert_eq!(after, before);
}

#[laravel::test(app = create)]
async fn owners_get_403_on_every_admin_endpoint(app: Application) {
    let before = head(&app).await;
    for (method, path) in ADMIN_ENDPOINTS {
        // Even for her own project.
        let status = request(&app, MOM, method, path).await;
        assert_eq!(status, 403, "{method} {path}");
    }
    assert_eq!(head(&app).await, before);
}

#[laravel::test(app = create)]
async fn nothing_is_served_without_a_valid_token(app: Application) {
    let paths = PROJECT_ENDPOINTS.into_iter().chain(ADMIN_ENDPOINTS);
    let paths = paths.filter(|(method, _)| *method == "GET");
    for path in paths.map(|(_, path)| path).chain(["/", "/nothing"]) {
        app.get(path).await.assert_status(401);
        app.get(path)
            .header("cf-access-jwt-assertion", "eyJhbGciOiJub25lIn0.e30.")
            .await
            .assert_status(401);
        app.get(path)
            .header("x-auth-request-email", ADMIN)
            .header("cf-access-authenticated-user-email", ADMIN)
            .await
            .assert_status(401);
    }
    sign_in(&app, "grandpa@family.com")
        .get("/")
        .await
        .assert_forbidden();
}

#[laravel::test(app = create)]
async fn only_own_host_names_are_served(app: Application) {
    let host = |host: &'static str| {
        app.get("/")
            .header("host", host)
            .header("cf-access-jwt-assertion", token(MOM))
    };
    host("projects.family.com").await.assert_ok();
    host("settings.family.com").await.assert_status(400);
}

#[laravel::test(app = create)]
async fn unknown_things_are_404(app: Application) {
    let admin = sign_in(&app, ADMIN);
    for path in [
        "/nothing",
        "/projects/does-not-exist",
        "/projects/Not_An_ID",
        // A Git app has no snapshots.
        "/projects/mail-guard/snapshots",
    ] {
        assert_eq!(admin.get(path).await.status(), 404, "{path}");
    }
    for path in [
        "/projects/mail-guard/jobs/dance",
        "/projects/mail-guard/jobs/promote-staging-to-production",
        "/projects/moms-garden-blog/jobs/sync-mirror",
    ] {
        let response = admin.send("POST", path, json!({})).await;
        assert_eq!(response.status(), 404, "{path}");
    }
}
