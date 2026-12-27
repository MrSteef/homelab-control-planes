use std::sync::Arc;

use homelab_adapters::{
    PresenceAdapter,
    presence::{Heartbeat, TargetType},
};
use homelab_auth::{AuthenticatedUser, Authenticator};
use homelab_state_core::{
    StateRepo, StateSnapshot,
    model::{CoreService, Id},
};
use laravel::{
    Error,
    http::{Next, middleware},
    inertia::{self, Props, props},
    prelude::*,
    task,
};

use super::{Current, may_enter};
use crate::{
    error,
    services::{DeployUpdated, Deployments},
};

/// Verifies the signed token of every request and loads the state for it.
#[middleware]
pub async fn authenticate(
    repo: Inject<StateRepo>,
    authenticator: Inject<Authenticator>,
    mut request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let snapshot = repo.read_snapshot().await.map_err(error::state)?;
    if !is_own_host(&request.host(), &snapshot) {
        laravel::abort!(400);
    }
    let user = sign_in(&authenticator, &request, &snapshot).await?;
    if request.method() == "GET" && !request.prefetch() {
        report_presence(user.user_id.clone()).await?;
    }
    let current = Current {
        user,
        snapshot: Arc::new(snapshot),
        origin_host: request.host(),
        client_device: request.header("user-agent").and_then(describe_device),
        client_ip: client_ip(&request),
    };
    request.extensions_mut().insert(current);
    Ok(next.run(request).await)
}

async fn sign_in(
    authenticator: &Authenticator,
    request: &Request,
    snapshot: &StateSnapshot,
) -> laravel::Result<AuthenticatedUser> {
    authenticator
        .authenticate(request.headers(), &snapshot.state.access)
        .await
        .map_err(|error| {
            tracing::info!("refused a request: {error}");
            Error::new(error.status(), error)
        })
}

/// Guards the WebSocket server, which is a process of its own.
#[middleware]
pub async fn authenticate_socket(
    repo: Inject<StateRepo>,
    authenticator: Inject<Authenticator>,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    let path = request.path();
    // This application publishes to `/apps/`. Reverb checks its signature.
    if !path.starts_with("/apps/") && path != "/up" {
        let snapshot = repo.read_snapshot().await.map_err(error::state)?;
        let user = sign_in(&authenticator, &request, &snapshot).await?;
        if !may_enter(&user) {
            laravel::abort!(403);
        }
    }
    Ok(next.run(request).await)
}

/// Anything else would end up in redirects and in the audit log.
fn is_own_host(host: &str, snapshot: &StateSnapshot) -> bool {
    let name = |host: &str| host.split(':').next().unwrap_or_default().to_lowercase();
    let host = name(host);
    let app_url = laravel::config().app.url.clone();
    let app_host = app_url.split("://").nth(1).unwrap_or(&app_url);
    let app_host = app_host.split('/').next().unwrap_or_default();
    host == name(app_host)
        || snapshot
            .state
            .system
            .service(CoreService::AppStore)
            .is_some_and(|domains| domains.iter().any(|domain| domain == host))
}

/// Cloudflare and Caddy each overwrite their own header, so a client cannot
/// choose what the audit log says as long as it goes through one of them.
fn client_ip(request: &Request) -> String {
    let header = if request.header("cf-access-jwt-assertion").is_some() {
        "cf-connecting-ip"
    } else {
        "x-real-ip"
    };
    request
        .header(header)
        .and_then(|ip| ip.trim().parse().ok())
        .unwrap_or_else(|| request.ip())
        .to_string()
}

/// For example "Firefox on Linux".
fn describe_device(user_agent: &str) -> Option<String> {
    // The first match counts: many browsers also claim to be others.
    let find = |names: &[(&str, &'static str)]| {
        names
            .iter()
            .find(|(needle, _)| user_agent.contains(needle))
            .map(|(_, name)| *name)
    };
    let browser = find(&[
        ("Edg", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("FxiOS/", "Firefox"),
        ("CriOS/", "Chrome"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]);
    let system = find(&[
        ("iPhone", "iPhone"),
        ("iPad", "iPad"),
        ("Android", "Android"),
        ("CrOS", "ChromeOS"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("Linux", "Linux"),
    ]);
    match (browser, system) {
        (Some(browser), Some(system)) => Some(format!("{browser} on {system}")),
        (one, other) => one.or(other).map(str::to_owned),
    }
}

/// Best effort: the app store must also work without the presence service.
async fn report_presence(user_id: Id) -> laravel::Result<()> {
    let presence = laravel::resolve::<dyn PresenceAdapter>().await?;
    task::background(async move {
        let heartbeat = Heartbeat {
            user_id,
            target_type: TargetType::WebApp,
            target_id: CoreService::AppStore.as_str().to_owned(),
            device_commit_sha: None,
        };
        if let Err(error) = presence.heartbeat(&heartbeat).await {
            tracing::debug!("heartbeat not recorded: {error}");
        }
        Ok(())
    })
}

/// Everyone else has nothing to install apps on. Pages explain that.
#[middleware]
pub async fn require_desktop(
    current: Current,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if may_enter(&current.user) {
        return Ok(next.run(request).await);
    }
    if request.method() != "GET" || request.wants_json() {
        laravel::abort!(403, "Desktop access is not enabled for you.");
    }
    let page = inertia::render("NoAccess", ());
    Ok((StatusCode::FORBIDDEN, page).into_response())
}

/// Guards everything under `/admin`.
#[middleware]
pub async fn require_admin(
    current: Current,
    request: Request,
    next: Next,
) -> laravel::Result<Response> {
    if !current.user.is_admin() {
        laravel::abort!(403, "Only an admin may do this.");
    }
    Ok(next.run(request).await)
}

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let Some(current) = request.extension::<Current>() else {
            return Err(laravel::abort(401));
        };
        let user = &current.user;
        Ok(props! {
            user => serde_json::json!({
                "id": user.user_id,
                "display_name": user.display_name,
                "is_admin": user.is_admin(),
            }),
            if may_enter(user) {
                deploy => inertia::live(
                    serde_json::json!(laravel::resolve::<Deployments>().await?.status()),
                    inertia::on_channel::<DeployUpdated>(DeployUpdated::channel()?),
                ),
            }
        })
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_described_in_words() {
        let cases = [
            (
                "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0",
                Some("Firefox on Linux"),
            ),
            (
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36 Edg/140.0.0.0",
                Some("Edge on Windows"),
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1",
                Some("Safari on iPhone"),
            ),
            ("curl/8.0", None),
        ];
        for (user_agent, expected) in cases {
            assert_eq!(describe_device(user_agent).as_deref(), expected);
        }
    }
}
