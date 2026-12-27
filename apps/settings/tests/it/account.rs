//! My Account.

use std::sync::{Arc, Mutex};

use homelab_adapters::{AdapterError, SecretsAdapter, secrets::SecretPath};
use homelab_state_core::EntityKey;
use laravel::testing::prelude::*;
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use sha_crypt::{PasswordVerifier, ShaCrypt};

use crate::support::*;

fn inbox(id: &str) -> Value {
    json!({
        "id": id,
        "label": "Work",
        "address": "work@example.com",
        "provider": { "type": "gmail" },
        "enabled": true,
    })
}

async fn user_etag(app: &Application, user: &str) -> String {
    etag(app, EntityKey::User(id(user))).await
}

async fn exists(app: &Application, path: SecretPath) -> bool {
    let secrets = app.resolve::<dyn SecretsAdapter>().await;
    secrets.exists(&path).await.unwrap()
}

fn inbox_secret(user: &str, inbox: &str) -> SecretPath {
    SecretPath::Inbox {
        user: id(user),
        inbox: id(inbox),
    }
}

/// Remembers what was stored; the development adapter masks it.
#[derive(Default)]
struct LastSecret(Mutex<Option<String>>);

#[async_trait::async_trait]
impl SecretsAdapter for LastSecret {
    async fn put(&self, _: &SecretPath, value: SecretString) -> Result<(), AdapterError> {
        *self.0.lock().unwrap() = Some(value.expose_secret().to_owned());
        Ok(())
    }

    async fn delete(&self, _: &SecretPath) -> Result<(), AdapterError> {
        Ok(())
    }

    async fn exists(&self, _: &SecretPath) -> Result<bool, AdapterError> {
        Ok(false)
    }
}

#[laravel::test(app = create)]
async fn users_manage_their_own_inboxes(app: Application) {
    let mom = sign_in(&app, MOM);
    let body = json!({ "etag": user_etag(&app, "mom").await, "inbox": inbox("work") });
    mom.send("POST", "/account/mom/inboxes", body)
        .await
        .assert_redirect();

    let password = json!({ "password": " correct horse " });
    mom.send("PUT", "/account/mom/inboxes/work/password", password)
        .await
        .assert_redirect();
    assert!(exists(&app, inbox_secret("mom", "work")).await);

    let page = mom.get("/account").await;
    page.assert_ok()
        .assert_inertia()
        .component("Account")
        .equals("inbox_passwords", json!({ "gmail": false, "work": true }))
        .equals("features.code", false);
    assert!(!page.text().contains("correct horse"));

    let mut disabled = inbox("work");
    disabled["enabled"] = false.into();
    let body = json!({ "etag": user_etag(&app, "mom").await, "inbox": disabled });
    mom.send("PUT", "/account/mom/inboxes/work", body)
        .await
        .assert_redirect();
    let inboxes = &state(&app).await.access.users[&id("mom")].inboxes;
    assert!(!inboxes.iter().find(|i| i.id == id("work")).unwrap().enabled);

    let body = json!({ "etag": user_etag(&app, "mom").await });
    mom.send("DELETE", "/account/mom/inboxes/work", body)
        .await
        .assert_redirect();
    assert_eq!(state(&app).await.access.users[&id("mom")].inboxes.len(), 1);
    assert!(!exists(&app, inbox_secret("mom", "work")).await);
}

#[laravel::test(app = create)]
async fn users_cannot_touch_the_account_of_others(app: Application) {
    let brother = sign_in(&app, BROTHER);
    let before = state(&app).await;
    let etag = user_etag(&app, "mom").await;
    let password = json!({ "password": "long enough" });
    brother.get("/account?user=mom").await.assert_forbidden();
    for (method, path, body) in [
        (
            "POST",
            "/account/mom/inboxes",
            json!({ "etag": etag, "inbox": inbox("work") }),
        ),
        (
            "PUT",
            "/account/mom/inboxes/gmail",
            json!({ "etag": etag, "inbox": inbox("gmail") }),
        ),
        (
            "DELETE",
            "/account/mom/inboxes/gmail",
            json!({ "etag": etag }),
        ),
        (
            "PUT",
            "/account/mom/inboxes/gmail/password",
            password.clone(),
        ),
        ("PUT", "/account/mom/chromebook-password", password),
    ] {
        let response = brother.send(method, path, body).await;
        assert_eq!(response.status(), 403, "{method} {path}");
    }
    assert_eq!(state(&app).await, before);
    assert!(!exists(&app, inbox_secret("mom", "gmail")).await);
    let chromebook = SecretPath::ChromebookPasswordHash { user: id("mom") };
    assert!(!exists(&app, chromebook).await);
}

#[laravel::test(app = create)]
async fn the_chromebook_password_is_stored_as_a_hash(app: Application) {
    let secrets = Arc::new(LastSecret::default());
    app.swap_as::<dyn SecretsAdapter>(secrets.clone());
    let password = json!({ "password": "correct horse" });
    sign_in(&app, MOM)
        .send("PUT", "/account/mom/chromebook-password", password.clone())
        .await
        .assert_redirect();
    let hash = secrets.0.lock().unwrap().clone().unwrap();
    assert!(hash.starts_with("$6$"), "{hash}");
    ShaCrypt::default()
        .verify_password(b"correct horse", hash.as_str())
        .unwrap();

    // The brother has no Chromebook.
    sign_in(&app, BROTHER)
        .send(
            "PUT",
            "/account/brother/chromebook-password",
            password.clone(),
        )
        .await
        .assert_forbidden();
    // An admin may set it for someone else.
    sign_in(&app, ADMIN)
        .send("PUT", "/account/grandpa/chromebook-password", password)
        .await
        .assert_redirect();
}

#[laravel::test(app = create)]
async fn inboxes_need_the_email_sync_feature(app: Application) {
    let body = json!({ "etag": user_etag(&app, "grandpa").await, "inbox": inbox("work") });
    sign_in(&app, ADMIN)
        .send("POST", "/account/grandpa/inboxes", body)
        .await
        .assert_forbidden();
}
