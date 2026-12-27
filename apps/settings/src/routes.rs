use laravel::{http::middleware::Timeout, prelude::*};

use crate::http::{
    handlers::{
        account, activity, cloudflare, devices, fleet, groups, profiles, settings, system, users,
    },
    middleware::require_admin,
};

/// Everything is in the `web` group, which starts with `authenticate`.
pub fn web(route: &mut Router) {
    route.get("/", settings::show);
    route.put("/settings/{user}", settings::update);
    route.get("/devices", devices::show);

    route.get("/account", account::show);
    route.prefix("/account/{user}").group(|route| {
        route.post("/inboxes", account::add_inbox);
        route.put("/inboxes/{inbox}", account::update_inbox);
        route.delete("/inboxes/{inbox}", account::delete_inbox);
        route.put("/inboxes/{inbox}/password", account::set_inbox_password);
        route.put("/chromebook-password", account::set_chromebook_password);
    });

    route.get("/activity", activity::index);
    route.get("/activity/{sha}", activity::diff);

    route
        .prefix("/admin")
        .middleware(require_admin)
        .group(admin);

    // Inside the group, so that unknown paths need a login as well.
    route.fallback(async || laravel::abort(404));
}

fn admin(route: &mut Router) {
    route.post("/revert/{sha}", activity::revert);

    route.get("/users", users::index);
    route.post("/users", users::store);
    route.put("/users/{user}", users::update);
    route.delete("/users/{user}", users::destroy);
    route.post("/orphans/prune", users::prune_orphans);

    route.get("/groups", groups::index);
    route.post("/groups", groups::store);
    route.put("/groups/{group}", groups::update);
    route.delete("/groups/{group}", groups::destroy);

    route.get("/profiles", profiles::index);
    route.post("/profiles", profiles::store);
    route.put("/profiles/{profile}", profiles::update);
    route.delete("/profiles/{profile}", profiles::destroy);
    route.put("/default-profile", profiles::set_default);
    route.post("/profiles/{profile}/users/{user}", profiles::assign);
    route.post("/profiles/{profile}/users/{user}/sync", profiles::sync);

    route.get("/fleet", fleet::show);

    route.get("/system", system::show);
    route.put("/system/domains", system::update_domains);
    route.put("/system/auth", system::update_auth);
    route.put("/system/maintenance", system::update_maintenance);
    route.post("/devices", system::add_device);
    route.put("/devices/{device}", system::update_device);
    route.delete("/devices/{device}", system::delete_device);
    route.post("/gc", system::collect_garbage);
    route.put("/secrets/{key}", system::rotate_secret);

    // These wait for the Cloudflare API.
    route
        .prefix("/cloudflare")
        .middleware(Timeout::after(2.minutes()))
        .group(|route| {
            route.get("/plan", cloudflare::plan);
            route.post("/sync", cloudflare::sync);
            route.get("/seats", cloudflare::seats);
            route.post("/seats/reclaim", cloudflare::reclaim_seats);
        });
}
