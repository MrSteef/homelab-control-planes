//! The device menu, against the real presence service.

use std::sync::Arc;

use homelab_adapters::{
    DeployAdapter, HttpPresenceClient, PresenceAdapter,
    presence::{Heartbeat, TargetType},
};
use homelab_state_core::StateRepo;
use laravel::testing::prelude::*;
use presence::{router, store::Store, system_clock};
use serde_json::{Value, json};

use crate::support::*;

const SECRET: &str = "shared-secret";

/// Starts `apps/presence` on a free port and lets the app store use it.
async fn start_presence(app: &Application) -> Arc<HttpPresenceClient> {
    let repo = app.resolve::<StateRepo>().await;
    let database = repo.path().join("presence.sqlite");
    let store = Store::open(&database).await.unwrap();
    let service = presence::App::new((*repo).clone(), store, SECRET.into(), system_clock);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(service)).await });

    let client = HttpPresenceClient::from_lookup(|name| match name {
        "PRESENCE_API_URL" => Some(url.clone()),
        "PRESENCE_API_SECRET" => Some(SECRET.to_owned()),
        _ => None,
    });
    let client = Arc::new(client.unwrap());
    app.swap_as::<dyn PresenceAdapter>(client.clone());
    client
}

async fn use_device(presence: &HttpPresenceClient, user: &str, device: &str) {
    let heartbeat = Heartbeat {
        user_id: id(user),
        target_type: TargetType::Device,
        target_id: device.into(),
        device_commit_sha: Some("0123abc".into()),
    };
    presence.heartbeat(&heartbeat).await.unwrap();
}

async fn devices(app: &Application, email: &str) -> Value {
    let response = sign_in(app, email).get("/devices").await;
    response.assert_ok();
    let body: Value = serde_json::from_str(&response.text()).unwrap();
    body["devices"].clone()
}

#[laravel::test(app = create)]
async fn own_devices_are_listed_with_their_state(app: Application) {
    let presence = start_presence(&app).await;
    assert_eq!(devices(&app, MOM).await, json!([]));
    use_device(&presence, "mom", "server").await;
    use_device(&presence, "stefan", "desktop-nixos").await;

    let before = devices(&app, MOM).await;
    assert_eq!(before.as_array().unwrap().len(), 1);
    assert_eq!(before[0]["id"], "server");
    assert_eq!(before[0]["status"], "unknown");
    // What the device said itself.
    assert_eq!(before[0]["commit_sha"], "0123abc");
    assert!(before[0]["last_seen_at"].as_i64().unwrap() > 0);

    let path = "/users/mom/packages/krita";
    let response = sign_in(&app, MOM).send("PUT", path, json!({})).await;
    response.assert_redirect();
    let mut after = devices(&app, MOM).await;
    for _ in 0..100 {
        if after[0]["status"] == "synced" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        after = devices(&app, MOM).await;
    }
    assert_eq!(after[0]["status"], "synced");
    assert_eq!(after[0]["commit_sha"], json!(head(&app).await));

    // Also for admins only their own.
    let own = devices(&app, ADMIN).await;
    assert_eq!(own.as_array().unwrap().len(), 1);
    assert_eq!(own[0]["id"], "desktop-nixos");
}

#[laravel::test(app = create)]
async fn everything_works_without_the_presence_service(app: Application) {
    // The real client, and nobody who answers.
    let client = HttpPresenceClient::from_lookup(|name| match name {
        "PRESENCE_API_URL" => Some("http://127.0.0.1:9".to_owned()),
        "PRESENCE_API_SECRET" => Some(SECRET.to_owned()),
        _ => None,
    });
    app.swap_as::<dyn PresenceAdapter>(Arc::new(client.unwrap()));
    assert_eq!(devices(&app, MOM).await, Value::Null);
    let mom = sign_in(&app, MOM);
    mom.get("/").await.assert_ok();
    let response = mom.send("PUT", "/users/mom/packages/krita", json!({}));
    response.await.assert_redirect();
}

#[laravel::test(app = create)]
async fn devices_are_listed_while_the_deploy_system_is_unreachable(app: Application) {
    let presence = start_presence(&app).await;
    app.swap_as::<dyn DeployAdapter>(Arc::new(ManualDeploy::default()));
    use_device(&presence, "mom", "server").await;
    let found = devices(&app, MOM).await;
    assert_eq!(found[0]["status"], "unknown");
    assert_eq!(found[0]["commit_sha"], "0123abc");
}
