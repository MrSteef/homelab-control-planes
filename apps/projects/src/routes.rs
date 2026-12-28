use homelab_web::{cloudflare, middleware::require_admin};
use laravel::{http::middleware::Timeout, prelude::*};

use crate::http::handlers::{create, dashboard, jobs, projects};

/// Everything is in the `web` group, which starts with `authenticate` and ends
/// with `require_projects`.
pub fn web(route: &mut Router) {
    route.get("/", dashboard::index);

    // Every handler checks that the user owns the project.
    route.prefix("/projects/{project}").group(|route| {
        route.get("/", projects::show);
        route.put("/", projects::update);
        route.put("/{environment}/state", projects::set_state);
        route.get("/jobs", jobs::index);
        route.post("/jobs/{job}", jobs::start);
        route.get("/snapshots", jobs::snapshots);
    });

    route
        .prefix("/admin")
        .middleware(require_admin)
        .group(admin);

    // Inside the group, so that unknown paths need a login as well.
    route.fallback(async || laravel::abort(404));
}

fn admin(route: &mut Router) {
    route.get("/new", create::show);
    route.post("/projects", create::store);
    route.delete("/projects/{project}", projects::destroy);

    // This waits for the Cloudflare API.
    route
        .get("/cloudflare/plan", cloudflare::plan)
        .middleware(Timeout::after(2.minutes()));
    route.post("/cloudflare/sync", cloudflare::sync);
}
