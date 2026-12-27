//! Admin: who was last seen where.

use homelab_adapters::{FleetHealthAdapter, PresenceAdapter};
use laravel::{
    inertia::{self, Page, props},
    prelude::*,
};

use crate::http::Current;

pub async fn show(
    current: Current,
    presence: Inject<dyn PresenceAdapter>,
    health: Inject<dyn FleetHealthAdapter>,
) -> laravel::Result<Page> {
    let maintenance = &current.state().system.maintenance;
    let (matrix, health) = laravel::task::join!(presence.matrix(), health.health(maintenance));
    let error = matrix.as_ref().err().map(ToString::to_string);
    Ok(inertia::render(
        "admin/Fleet",
        props! {
            matrix => matrix.ok(),
            error,
            deployment => health.ok().map(|health| health.deployment),
        },
    ))
}
