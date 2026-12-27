//! Admin pages: users, groups, system and Cloudflare.

use std::sync::{Arc, atomic::Ordering};

use homelab_adapters::CloudflareAdapter;
use homelab_state_core::{EntityKey, StateRepo};
use laravel::testing::prelude::*;
use serde_json::{Value, json};

use crate::support::*;

fn user(name: &str, email: &str) -> Value {
    json!({
        "display_name": name,
        "email": email,
        "role": "user",
        "enabled": true,
        "groups": ["family"],
        "features": {
            "ai_chat": false,
            "ai_personal_index": false,
            "ai_shared_index": false,
            "chromebook": false,
            "code": true,
            "email_sync": false,
            "nas": false,
            "photos": true,
            "projects": false,
            "vaultwarden": false,
            "web_desktop": false,
        },
        "shared_nas_access": {},
        "ecosystem_roles": {},
    })
}

/// Waits for the background sync and returns its last result.
async fn synced(app: &Application) -> Value {
    for _ in 0..200 {
        let page = sign_in(app, ADMIN).get("/admin/groups").await;
        let status = props(&page)["cloudflare"].clone();
        if status["is_running"] == false && !status["last"].is_null() {
            return status["last"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the sync did not finish");
}

#[laravel::test(app = create)]
async fn users_can_be_added_edited_and_deleted(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let body = json!({ "id": "aunt", "user": user(" Aunt ", "Aunt@Family.com") });
    admin
        .send("POST", "/admin/users", body.clone())
        .await
        .assert_redirect();
    let aunt = state(&app).await.access.users[&id("aunt")].clone();
    assert_eq!(
        (&*aunt.display_name, &*aunt.email),
        ("Aunt", "aunt@family.com")
    );
    assert!(aunt.features.code);
    admin
        .send("POST", "/admin/users", body)
        .await
        .assert_status(422);

    let mut disabled = user("Aunt", "aunt@family.com");
    disabled["enabled"] = false.into();
    let entity = EntityKey::User(id("aunt"));
    let body = json!({ "etag": etag(&app, entity.clone()).await, "user": disabled });
    admin
        .send("PUT", "/admin/users/aunt", body)
        .await
        .assert_redirect();
    assert!(last_commit(&app).await.starts_with("Disable user Aunt\n"));

    let body = json!({ "etag": etag(&app, entity).await });
    admin
        .send("DELETE", "/admin/users/aunt", body)
        .await
        .assert_redirect();
    assert!(!state(&app).await.access.users.contains_key(&id("aunt")));
}

#[laravel::test(app = create)]
async fn editing_a_user_keeps_the_inboxes(app: Application) {
    let entity = EntityKey::User(id("brother"));
    let mut form = user("Brother", "brother@family.com");
    form["features"]["projects"] = true.into();
    let body = json!({ "etag": etag(&app, entity).await, "user": form });
    sign_in(&app, ADMIN)
        .send("PUT", "/admin/users/brother", body)
        .await
        .assert_redirect();
    let brother = &state(&app).await.access.users[&id("brother")];
    assert_eq!(brother.inboxes.len(), 1);
}

#[laravel::test(app = create)]
async fn deletes_that_would_break_something_are_refused(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let body = json!({ "etag": etag(&app, EntityKey::User(id("stefan"))).await });
    admin
        .send("DELETE", "/admin/users/stefan", body)
        .await
        .assert_status(422);
    let body = json!({ "etag": etag(&app, EntityKey::Group(id("family"))).await });
    admin
        .send("DELETE", "/admin/groups/family", body)
        .await
        .assert_status(422);
}

#[laravel::test(app = create)]
async fn leftovers_of_deleted_users_can_be_pruned(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let body = json!({ "id": "aunt", "user": user("Aunt", "aunt@family.com") });
    admin
        .send("POST", "/admin/users", body)
        .await
        .assert_redirect();
    let entity = EntityKey::SettingsUser(id("aunt"));
    let body = json!({ "etag": etag(&app, entity).await, "overrides": { "theme": "light" } });
    admin
        .send("PUT", "/settings/aunt", body)
        .await
        .assert_redirect();
    let body = json!({ "etag": etag(&app, EntityKey::User(id("aunt"))).await });
    admin
        .send("DELETE", "/admin/users/aunt", body)
        .await
        .assert_redirect();
    let page = admin.get("/admin/users").await;
    page.assert_inertia().equals("orphans", json!(["aunt"]));
    admin
        .send("POST", "/admin/orphans/prune", json!({}))
        .await
        .assert_redirect();
    assert!(!state(&app).await.settings.users.contains_key(&id("aunt")));
}

#[laravel::test(app = create)]
async fn changes_are_saved_while_cloudflare_is_unreachable(app: Application) {
    let cloudflare = Arc::new(OfflineCloudflare::default());
    app.swap_as::<dyn CloudflareAdapter>(cloudflare.clone());
    let group = json!({
        "display_name": "Neighbours",
        "home_sensors_mcp": false,
        "shared_ai_index": false,
        "shared_nas": false,
    });
    sign_in(&app, ADMIN)
        .send(
            "POST",
            "/admin/groups",
            json!({ "id": "neighbours", "group": group }),
        )
        .await
        .assert_redirect();
    let groups = state(&app).await.access.groups;
    assert!(groups.contains_key(&id("neighbours")));
    assert_eq!(synced(&app).await["error"], "Cloudflare: cannot connect");
    assert_eq!(cloudflare.attempts.load(Ordering::Relaxed), 1);
}

#[laravel::test(app = create)]
async fn cloudflare_can_be_previewed_and_synced(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let plan = admin.get("/admin/cloudflare/plan").await;
    plan.assert_ok();
    let plan: Value = serde_json::from_str(&plan.text()).unwrap();
    assert_ne!(plan["changes"], json!([]));
    admin.get("/admin/cloudflare/seats").await.assert_ok();
    admin
        .send("POST", "/admin/cloudflare/sync", json!({}))
        .await
        .assert_redirect();
    assert!(synced(&app).await["error"].is_null());
    let page = admin.get("/admin/groups").await;
    page.assert_inertia().equals("cloudflare.is_dry_run", true);
    admin
        .send("POST", "/admin/cloudflare/seats/reclaim", json!({}))
        .await
        .assert_redirect();
}

#[laravel::test(app = create)]
async fn system_sections_have_their_own_etags(app: Application) {
    let admin = sign_in(&app, ADMIN);
    let page = admin.get("/admin/system").await;
    let props = props(&page);
    let mut maintenance = props["maintenance"].clone();
    maintenance["presence_history_retention_days"] = 90.into();
    let maintenance = json!({ "etag": props["etags"]["maintenance"], "value": maintenance });
    admin
        .send("PUT", "/admin/system/maintenance", maintenance.clone())
        .await
        .assert_redirect();
    // Based on the same page: the first is outdated, the second is not.
    admin
        .send("PUT", "/admin/system/maintenance", maintenance)
        .await
        .assert_status(409);
    let mut auth = props["auth"].clone();
    auth["inactive_seat_reclaim_days"] = 30.into();
    admin
        .send(
            "PUT",
            "/admin/system/auth",
            json!({ "etag": props["etags"]["auth"], "value": auth }),
        )
        .await
        .assert_redirect();
    let system = state(&app).await.system;
    assert_eq!(system.maintenance.presence_history_retention_days, Some(90));
}

#[laravel::test(app = create)]
async fn a_new_server_replaces_the_old_one(app: Application) {
    let device = json!({
        "display_name": "New Server",
        "role": "server",
        "lan_ip": "192.168.1.60",
        "tailscale_hostname": "server-2",
    });
    sign_in(&app, ADMIN)
        .send(
            "POST",
            "/admin/devices",
            json!({ "id": "server-2", "device": device }),
        )
        .await
        .assert_redirect();
    let devices = serde_json::to_value(state(&app).await.system.devices).unwrap();
    assert_eq!(devices["server"]["role"], "workstation");
    assert_eq!(devices["server"]["lan_ip"], "192.168.1.50");
}

#[laravel::test(app = create)]
async fn system_secrets_are_write_only(app: Application) {
    let admin = sign_in(&app, ADMIN);
    admin
        .send(
            "PUT",
            "/admin/secrets/cloudflare-api-token",
            json!({ "password": "very secret" }),
        )
        .await
        .assert_redirect();
    let page = admin.get("/admin/system").await;
    page.assert_inertia()
        .equals("secrets.cloudflare-api-token", true)
        .equals("secrets.presence-api-secret", false);
    assert!(!page.text().contains("very secret"));
    let repo = app.resolve::<StateRepo>().await;
    assert_eq!(git(repo.path(), &["log", "--oneline"]).lines().count(), 1);
}

#[laravel::test(app = create)]
async fn the_fleet_page_works_without_the_presence_service(app: Application) {
    sign_in(&app, ADMIN)
        .get("/admin/fleet")
        .await
        .assert_ok()
        .assert_inertia()
        .equals("matrix", Value::Null)
        .equals("error", "presence: cannot connect");
}

#[laravel::test(app = create)]
async fn garbage_can_be_collected(app: Application) {
    sign_in(&app, ADMIN)
        .send("POST", "/admin/gc", json!({}))
        .await
        .assert_redirect();
}
