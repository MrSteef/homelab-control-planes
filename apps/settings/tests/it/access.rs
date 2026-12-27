//! Who may reach what.

use laravel::testing::prelude::*;
use serde_json::Value;

use crate::support::*;

const ADMIN_ENDPOINTS: [(&str, &str); 31] = [
    ("GET", "/admin/users"),
    ("POST", "/admin/users"),
    ("PUT", "/admin/users/mom"),
    ("DELETE", "/admin/users/mom"),
    ("POST", "/admin/orphans/prune"),
    ("GET", "/admin/groups"),
    ("POST", "/admin/groups"),
    ("PUT", "/admin/groups/family"),
    ("DELETE", "/admin/groups/family"),
    ("GET", "/admin/profiles"),
    ("POST", "/admin/profiles"),
    ("PUT", "/admin/profiles/family"),
    ("DELETE", "/admin/profiles/family"),
    ("PUT", "/admin/default-profile"),
    ("POST", "/admin/profiles/family/users/mom"),
    ("POST", "/admin/profiles/large-text/users/mom/sync"),
    ("GET", "/admin/fleet"),
    ("GET", "/admin/system"),
    ("PUT", "/admin/system/domains"),
    ("PUT", "/admin/system/auth"),
    ("PUT", "/admin/system/maintenance"),
    ("POST", "/admin/devices"),
    ("PUT", "/admin/devices/server"),
    ("DELETE", "/admin/devices/server"),
    ("POST", "/admin/gc"),
    ("PUT", "/admin/secrets/some-key"),
    ("GET", "/admin/cloudflare/plan"),
    ("POST", "/admin/cloudflare/sync"),
    ("GET", "/admin/cloudflare/seats"),
    ("POST", "/admin/cloudflare/seats/reclaim"),
    (
        "POST",
        "/admin/revert/0123456789012345678901234567890123456789",
    ),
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

/// Catches a route that is added outside the guarded group.
#[test]
fn the_list_of_admin_endpoints_is_complete() {
    let source = include_str!("../../src/routes.rs");
    let admin = source.split("fn admin(").nth(1).unwrap();
    let declared = ["get", "post", "put", "delete"]
        .iter()
        .map(|method| admin.matches(&format!("route.{method}(")).count())
        .sum::<usize>();
    assert_eq!(declared, ADMIN_ENDPOINTS.len());
}

#[laravel::test(app = create)]
async fn nothing_is_served_without_a_valid_token(app: Application) {
    for path in [
        "/",
        "/account",
        "/activity",
        "/devices",
        "/admin/users",
        "/nothing",
    ] {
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
}

#[laravel::test(app = create)]
async fn disabled_and_unknown_users_are_refused(app: Application) {
    sign_in(&app, "grandpa@family.com")
        .get("/")
        .await
        .assert_forbidden();
    sign_in(&app, "nobody@family.com")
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
    host("settings.me.com").await.assert_ok();
    host("settings.me.com:443").await.assert_ok();
    host("evil.example").await.assert_status(400);
}

#[laravel::test(app = create)]
async fn unknown_pages_are_404_for_signed_in_users(app: Application) {
    sign_in(&app, MOM).get("/nothing").await.assert_not_found();
}

/// TLS ends at the proxy, so without its header a redirect would go to http.
#[laravel::test(app = create)]
async fn redirects_stay_on_https_behind_a_proxy(app: Application) {
    let response = app
        .post("/admin/gc")
        .header("host", "settings.me.com")
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-host", "evil.example")
        .header("cf-access-jwt-assertion", token(ADMIN))
        .json(serde_json::json!({}))
        .await;
    response.assert_redirect_to("https://settings.me.com/");
}
