use homelab_web::middleware::require_admin;
use laravel::prelude::*;

use crate::http::handlers::{catalog, deploy, devices, packages, profiles};

/// Everything is in the `web` group, which starts with `authenticate` and ends
/// with `require_desktop`.
pub fn web(route: &mut Router) {
    route.get("/", catalog::index);
    route.get("/search", catalog::search);
    route.get("/devices", devices::show);
    route.get("/deploy", deploy::show);

    route.prefix("/users/{user}").group(|route| {
        route.put("/packages/{package}", packages::install);
        route.delete("/packages/{package}", packages::uninstall);
        route.post("/packages/{package}/reset", packages::reset);
        route.post("/reset", packages::reset_all);
    });

    route
        .prefix("/admin")
        .middleware(require_admin)
        .group(admin);

    // Inside the group, so that unknown paths need a login as well.
    route.fallback(async || laravel::abort(404));
}

fn admin(route: &mut Router) {
    route.get("/profiles", profiles::index);
    route.post("/profiles", profiles::store);
    route.put("/profiles/{profile}", profiles::update);
    route.delete("/profiles/{profile}", profiles::destroy);
    route.get("/profiles/{profile}/preview", profiles::preview);
    route.put("/default-profile", profiles::set_default);
    route.post("/profiles/{profile}/users/{user}", profiles::assign);
    route.post("/profiles/{profile}/users/{user}/sync", profiles::sync);
}
