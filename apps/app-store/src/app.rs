use homelab_state_core::model::CoreService;
use homelab_web::{HomelabServiceProvider, WebApp};
use laravel::{Application, foundation::ApplicationBuilder, inertia};

use crate::{
    http::middleware::{HandleInertiaRequests, require_desktop},
    routes, services,
};

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(HomelabServiceProvider(WebApp {
                service: CoreService::AppStore,
                title: "App store",
                name: env!("CARGO_PKG_NAME"),
                version: env!("CARGO_PKG_VERSION"),
            }));
        })
        .with_services(services::register)
        .with_routing(|routing, _| {
            routing.web(routes::web);
        })
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
                // Last, because it can answer with a page.
                web.append(require_desktop);
            });
        })
        .booted(async |app| services::check(&app).await)
}
