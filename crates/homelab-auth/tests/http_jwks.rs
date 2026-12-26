//! `HttpJwksSource` against a local server that can change keys or go down.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a panic is how a test fails; clippy.toml only covers #[test] functions, not their helpers"
)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use homelab_auth::{
    AuthError, HttpJwksSource, IssuerConfig, JwksSource, JwtVerifier, testing::EphemeralIssuer,
};
use http::StatusCode;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const FOREVER: Duration = Duration::from_secs(3600);

#[derive(Clone)]
struct Server {
    url: String,
    /// `None` answers 503.
    body: Arc<Mutex<Option<String>>>,
    requests: Arc<AtomicUsize>,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = Self {
            url: format!("http://{}/jwks.json", listener.local_addr().unwrap()),
            body: Arc::default(),
            requests: Arc::default(),
        };
        let handle = server.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                handle.requests.fetch_add(1, Ordering::SeqCst);
                let _ = stream.read(&mut [0; 4096]).await;
                let body = handle.body.lock().unwrap().clone();
                let (status, body) = body.map_or_else(
                    || ("503 Service Unavailable", String::new()),
                    |body| ("200 OK", body),
                );
                let response = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            }
        });
        server
    }

    fn publish(&self, issuer: &EphemeralIssuer) {
        *self.body.lock().unwrap() = Some(serde_json::to_string(&issuer.jwks().unwrap()).unwrap());
    }

    fn go_down(&self) {
        *self.body.lock().unwrap() = None;
    }

    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

fn config() -> IssuerConfig {
    IssuerConfig {
        issuer: "https://id.family.com".into(),
        audience: "settings".into(),
    }
}

fn verifier(server: &Server, max_age: Duration, cooldown: Duration) -> JwtVerifier {
    let source = HttpJwksSource::with_timing(&server.url, max_age, cooldown).unwrap();
    JwtVerifier::new(&config(), Arc::new(source))
}

#[tokio::test]
async fn keys_are_fetched_once_and_survive_an_outage() {
    let server = Server::start().await;
    let issuer = EphemeralIssuer::generate(config()).unwrap();
    server.publish(&issuer);
    let token = issuer.token("mom@family.com").unwrap();

    let cached = verifier(&server, FOREVER, FOREVER);
    for _ in 0..3 {
        assert_eq!(cached.verify(&token).await.unwrap(), "mom@family.com");
    }
    assert_eq!(server.requests(), 1);

    // Always stale and never cooling down: every use triggers a failing refresh.
    let stale = verifier(&server, Duration::ZERO, Duration::ZERO);
    stale.verify(&token).await.unwrap();
    server.go_down();
    for _ in 0..3 {
        stale.verify(&token).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert!(server.requests() > 2, "refreshes were attempted");
}

#[tokio::test]
async fn stale_keys_are_replaced_in_the_background() {
    let server = Server::start().await;
    let old = EphemeralIssuer::generate(config()).unwrap().with_kid("old");
    let new = EphemeralIssuer::generate(config()).unwrap().with_kid("new");
    server.publish(&old);
    let source = HttpJwksSource::with_timing(&server.url, Duration::ZERO, Duration::ZERO).unwrap();
    source.keys().await.unwrap();
    server.publish(&new);
    assert_eq!(
        *source.keys().await.unwrap(),
        old.jwks().unwrap(),
        "served from cache"
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while *source.keys().await.unwrap() != new.jwks().unwrap() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("background refresh");
}

#[tokio::test]
async fn key_rotation_is_picked_up_immediately() {
    let server = Server::start().await;
    let old = EphemeralIssuer::generate(config()).unwrap().with_kid("old");
    let new = EphemeralIssuer::generate(config()).unwrap().with_kid("new");
    server.publish(&old);
    let verifier = verifier(&server, FOREVER, Duration::ZERO);
    verifier
        .verify(&old.token("mom@family.com").unwrap())
        .await
        .unwrap();
    server.publish(&new);
    verifier
        .verify(&new.token("mom@family.com").unwrap())
        .await
        .unwrap();
}

#[tokio::test]
async fn made_up_key_ids_do_not_cause_a_request_each() {
    let server = Server::start().await;
    let issuer = EphemeralIssuer::generate(config()).unwrap();
    server.publish(&issuer);
    let verifier = verifier(&server, FOREVER, FOREVER);
    let forged = EphemeralIssuer::generate(config())
        .unwrap()
        .with_kid("made-up");
    for _ in 0..5 {
        let error = verifier
            .verify(&forged.token("x@y.zz").unwrap())
            .await
            .unwrap_err();
        assert_eq!(error.status(), StatusCode::UNAUTHORIZED);
    }
    assert_eq!(server.requests(), 1);
}

#[tokio::test]
async fn unreachable_issuer_without_cache_is_503() {
    let server = Server::start().await;
    let issuer = EphemeralIssuer::generate(config()).unwrap();
    let error = verifier(&server, FOREVER, Duration::ZERO)
        .verify(&issuer.token("mom@family.com").unwrap())
        .await
        .unwrap_err();
    assert!(matches!(error, AuthError::KeysUnavailable(_)));
    assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
}
