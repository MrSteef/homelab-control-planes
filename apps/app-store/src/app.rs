use laravel::{
    Application,
    config::broadcasting::ConnectionConfig,
    foundation::ApplicationBuilder,
    http::middleware::{ConvertEmptyStringsToNull, TrimStrings, TrustHosts},
    inertia,
};
use serde_json::json;

use crate::{
    config::Homelab,
    error,
    http::middleware::{HandleInertiaRequests, authenticate, authenticate_socket, require_desktop},
    routes, services,
};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_services(services::register)
        .with_routing(|routing, _| {
            routing.web(routes::web);
            routing.channels(routes::channels);
        })
        .with_middleware(|middleware, _| {
            // Handlers read JSON into the exact types of the state files, where
            // an empty string is not `null`.
            middleware.remove::<TrimStrings>();
            middleware.remove::<ConvertEmptyStringsToNull>();
            // cloudflared and Caddy run on the same machine. They do not
            // overwrite `X-Forwarded-Host`, so that one is ignored.
            middleware.trust_proxies(["127.0.0.0/8", "::1"]);
            middleware.trust_forwarded_headers(["X-Forwarded-For", "X-Forwarded-Proto"]);
            // `authenticate` checks the host, because the allowed ones are in
            // `system.json`.
            middleware.remove::<TrustHosts>();
            middleware.web(|web| {
                // Before everything else, also for unknown paths.
                web.prepend(authenticate);
                web.append(inertia::middleware(HandleInertiaRequests));
                // Last, because it can answer with a page.
                web.append(require_desktop);
            });
        })
        .with_reverb(|reverb, _| {
            reverb.middleware(authenticate_socket);
        })
        .with_views(|views, config| {
            let broadcasting = &config.broadcasting;
            let key = match broadcasting.connections.get(&broadcasting.default) {
                Some(ConnectionConfig::Reverb(reverb)) => Some(&reverb.key),
                _ => None,
            };
            let url = config.section::<Homelab>().websocket_url.clone();
            // The key is not a secret; it only says which application is meant.
            views.share("websocket", json!({ "key": key, "url": url }));
        })
        .with_errors(|errors, _| error::register(errors))
        .booted(async |app| services::check(&app).await)
}
