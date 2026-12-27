use laravel::{
    Application,
    foundation::ApplicationBuilder,
    http::middleware::{ConvertEmptyStringsToNull, TrimStrings, TrustHosts},
    inertia,
};

use crate::{
    error,
    http::middleware::{HandleInertiaRequests, authenticate},
    routes, services,
};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_services(services::register)
        .with_routing(|routing, _| {
            routing.web(routes::web);
        })
        .with_middleware(|middleware, _| {
            // Handlers read JSON into the exact types of the state files, where
            // an empty string is not `null` and a password may end in a space.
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
            });
        })
        .with_errors(|errors, _| error::register(errors))
        .booted(async |app| services::check(&app).await)
}
