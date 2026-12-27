//! Who may reach what.

use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

const ADMIN_ENDPOINTS: [(&str, &str); 8] = [
    ("GET", "/admin/profiles"),
    ("POST", "/admin/profiles"),
    ("PUT", "/admin/profiles/family"),
    ("DELETE", "/admin/profiles/developer"),
    ("GET", "/admin/profiles/family/preview?packages=vlc"),
    ("PUT", "/admin/default-profile"),
    ("POST", "/admin/profiles/developer/users/mom"),
    ("POST", "/admin/profiles/family/users/mom/sync"),
];

/// Everything else that changes something, for Brother himself.
const OWN_CHANGES: [(&str, &str); 5] = [
    ("PUT", "/users/brother/packages/gimp"),
    ("DELETE", "/users/brother/packages/vlc"),
    ("POST", "/users/brother/packages/vlc/reset"),
    ("POST", "/users/brother/reset"),
    ("POST", "/broadcasting/auth"),
];

#[laravel::test(app = create)]
async fn non_admins_get_403_on_every_admin_endpoint(app: Application) {
    let mom = sign_in(&app, MOM);
    let before = state(&app).await;
    for (method, path) in ADMIN_ENDPOINTS {
        let response = match method {
            "GET" => mom.get(path).await,
            _ => mom.send(method, path, Value::Null).await,
        };
        assert_eq!(response.status(), 403, "{method} {path}");
    }
    assert_eq!(state(&app).await, before);
}

/// Catches a route that is added without a test, or outside the guarded group.
#[test]
fn the_lists_of_endpoints_are_complete() {
    let source = include_str!("../../src/routes.rs");
    let (own, admin) = source.split_once("fn admin(").unwrap();
    let count = |source: &str, methods: &[&str]| {
        methods
            .iter()
            .map(|method| source.matches(&format!("route.{method}(")).count())
            .sum::<usize>()
    };
    assert_eq!(
        count(admin, &["get", "post", "put", "delete"]),
        ADMIN_ENDPOINTS.len()
    );
    // The framework adds `/broadcasting/auth`.
    assert_eq!(
        count(own, &["post", "put", "delete"]) + 1,
        OWN_CHANGES.len()
    );
}

#[laravel::test(app = create)]
async fn nothing_is_served_without_a_valid_token(app: Application) {
    for path in ["/", "/search", "/devices", "/admin/profiles", "/nothing"] {
        app.get(path).await.assert_status(401);
        app.get(path)
            .header("cf-access-jwt-assertion", "eyJhbGciOiJub25lIn0.e30.")
            .await
            .assert_status(401);
        // What the proxies would pass on must not count by itself.
        app.get(path)
            .header("x-forwarded-email", ADMIN)
            .header("x-auth-request-email", ADMIN)
            .header("cf-access-authenticated-user-email", ADMIN)
            .await
            .assert_status(401);
    }
    let body = json!({ "socket_id": "1.1", "channel_name": "private-deploys" });
    app.post("/broadcasting/auth")
        .json(body)
        .await
        .assert_status(401);
}

#[laravel::test(app = create)]
async fn disabled_and_unknown_users_are_refused(app: Application) {
    for email in ["grandpa@family.com", "nobody@family.com"] {
        sign_in(&app, email).get("/").await.assert_forbidden();
    }
}

#[laravel::test(app = create)]
async fn only_own_host_names_are_served(app: Application) {
    let host = |host: &'static str| {
        app.get("/")
            .header("host", host)
            .header("cf-access-jwt-assertion", token(MOM))
    };
    host("app-store.family.com").await.assert_ok();
    host("settings.family.com").await.assert_status(400);
    host("evil.example").await.assert_status(400);
}

#[laravel::test(app = create)]
async fn without_a_desktop_pages_explain_it_and_changes_are_refused(app: Application) {
    disable_desktop(&app).await;
    let brother = sign_in(&app, BROTHER);
    let before = head(&app).await;
    for path in ["/", "/?user=mom", "/admin/profiles", "/nothing"] {
        let page = brother.get(path).await;
        page.assert_status(403);
        let page = serde_json::to_value(page.assert_inertia().page()).unwrap();
        assert_eq!(page["component"], "NoAccess", "{path}");
        assert_eq!(page["props"]["user"]["display_name"], "Brother");
        assert_eq!(page["props"]["deploy"], Value::Null);
    }
    for path in ["/search", "/devices"] {
        let response = app
            .get(path)
            .header("cf-access-jwt-assertion", token(BROTHER))
            .header("accept", "application/json")
            .await;
        response.assert_status(403);
    }
    for (method, path) in OWN_CHANGES.into_iter().chain(ADMIN_ENDPOINTS) {
        if method != "GET" {
            let response = brother.send(method, path, Value::Null).await;
            assert_eq!(response.status(), 403, "{method} {path}");
        }
    }
    assert_eq!(head(&app).await, before);
}

#[laravel::test(app = create)]
async fn one_of_the_features_or_the_admin_role_is_enough(app: Application) {
    // Brother only has a web desktop.
    sign_in(&app, BROTHER).get("/").await.assert_ok();
    edit(&app, |state| {
        let users = &mut state.access.users;
        users.get_mut(&id("mom")).unwrap().features.web_desktop = false;
        let stefan = &mut users.get_mut(&id("stefan")).unwrap().features;
        stefan.web_desktop = false;
        stefan.chromebook = false;
    })
    .await;
    // Mom only has a Chromebook now, and Stefan is only an admin.
    for (email, path) in [(MOM, "mom"), (ADMIN, "stefan")] {
        let user = sign_in(&app, email);
        user.get("/").await.assert_ok();
        let path = format!("/users/{path}/packages/krita");
        user.send("PUT", &path, json!({})).await.assert_redirect();
    }
}

#[laravel::test(app = create)]
async fn unknown_pages_are_404_for_signed_in_users(app: Application) {
    sign_in(&app, MOM).get("/nothing").await.assert_not_found();
}
