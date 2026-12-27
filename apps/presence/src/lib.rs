//! Records who was last seen on which device and web app.
//!
//! Internal: every request, including one for an unknown path, needs the
//! shared secret in `X-Presence-Secret`.

pub mod config;
mod debounce;
pub mod matrix;
pub mod retention;
pub mod store;

use std::{sync::Arc, time::SystemTime};

use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use homelab_adapters::presence::{
    Heartbeat, HeartbeatReceipt, Matrix, SECRET_HEADER, TargetType, UserDevices,
};
use homelab_state_core::{StateError, StateRepo};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;
use subtle::ConstantTimeEq;

use crate::{debounce::Debounce, store::Store};

/// Returns the current time in Unix seconds.
pub type Clock = fn() -> i64;

pub struct App {
    pub repo: StateRepo,
    pub store: Store,
    secret: SecretString,
    debounce: Debounce,
    clock: Clock,
}

#[must_use]
pub fn system_clock() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs().cast_signed())
}

impl App {
    #[must_use]
    pub fn new(repo: StateRepo, store: Store, secret: SecretString, clock: Clock) -> Arc<Self> {
        Arc::new(Self {
            repo,
            store,
            secret,
            debounce: Debounce::default(),
            clock,
        })
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Unprocessable(&'static str),
    #[error("no such user")]
    NoSuchUser,
    #[error("cannot read the state repository: {0}")]
    State(#[from] StateError),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::NoSuchUser => StatusCode::NOT_FOUND,
            Self::State(_) | Self::Database(_) => {
                tracing::error!("{self}");
                StatusCode::SERVICE_UNAVAILABLE
            }
        };
        (status, Json(json!({ "error": self.to_string() }))).into_response()
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/heartbeat", post(heartbeat))
        .route("/api/matrix", get(get_matrix))
        .route("/api/user/{user_id}/devices", get(get_user_devices))
        .fallback(async || StatusCode::NOT_FOUND)
        // Added last, so that it also covers the fallback.
        .layer(middleware::from_fn_with_state(app.clone(), require_secret))
        .with_state(app)
}

async fn require_secret(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let secret = app.secret.expose_secret().as_bytes();
    let given = request.headers().get(SECRET_HEADER);
    if given.is_some_and(|given| bool::from(given.as_bytes().ct_eq(secret))) {
        next.run(request).await
    } else {
        StatusCode::UNAUTHORIZED.into_response()
    }
}

fn is_commit_sha(sha: &str) -> bool {
    (7..=64).contains(&sha.len()) && sha.bytes().all(|b| b.is_ascii_hexdigit())
}

async fn heartbeat(
    State(app): State<Arc<App>>,
    Json(heartbeat): Json<Heartbeat>,
) -> Result<Json<HeartbeatReceipt>, Error> {
    if let Some(sha) = &heartbeat.device_commit_sha {
        if heartbeat.target_type != TargetType::Device {
            return Err(Error::Unprocessable("only devices have a commit"));
        }
        if !is_commit_sha(sha) {
            return Err(Error::Unprocessable("device_commit_sha is not a Git hash"));
        }
    }
    let state = app.repo.read_snapshot().await?.state;
    if !state.access.users.contains_key(&heartbeat.user_id) {
        return Err(Error::Unprocessable("unknown user_id"));
    }
    if !matrix::target_exists(&state, heartbeat.target_type, &heartbeat.target_id) {
        return Err(Error::Unprocessable("unknown target_id"));
    }
    let now = app.now();
    let recorded = app.debounce.claim(&heartbeat, now);
    if recorded && let Err(error) = app.store.record(&heartbeat, now).await {
        app.debounce.release(&heartbeat);
        return Err(error.into());
    }
    Ok(Json(HeartbeatReceipt { recorded }))
}

async fn get_matrix(State(app): State<Arc<App>>) -> Result<Json<Matrix>, Error> {
    let state = app.repo.read_snapshot().await?.state;
    let devices = app.store.sightings(TargetType::Device).await?;
    let web_apps = app.store.sightings(TargetType::WebApp).await?;
    Ok(Json(matrix::matrix(&state, &devices, &web_apps, app.now())))
}

async fn get_user_devices(
    State(app): State<Arc<App>>,
    Path(user_id): Path<String>,
) -> Result<Json<UserDevices>, Error> {
    let state = app.repo.read_snapshot().await?.state;
    let sightings = app.store.sightings(TargetType::Device).await?;
    matrix::user_devices(&state, &user_id, sightings, app.now())
        .map(Json)
        .ok_or(Error::NoSuchUser)
}
