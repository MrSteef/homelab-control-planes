//! Admin: Cloudflare Access, DNS and seats.

use homelab_adapters::cloudflare::{CloudflarePlan, SeatRevocation};
use laravel::{inertia, prelude::*};
use serde_json::json;

use crate::{
    error,
    http::Current,
    services::{CloudflareSync, start_sync},
};

pub async fn plan(
    current: Current,
    cloudflare: Inject<CloudflareSync>,
) -> laravel::Result<Json<CloudflarePlan>> {
    let plan = cloudflare.adapter.plan_sync(&current.snapshot).await;
    plan.map(Json).map_err(error::adapter)
}

/// Returns at once; the page follows the status.
pub async fn sync(_: Current) -> laravel::Result<Redirect> {
    start_sync().await?;
    Ok(Redirect::back())
}

pub async fn seats(
    current: Current,
    cloudflare: Inject<CloudflareSync>,
) -> laravel::Result<Json<Vec<SeatRevocation>>> {
    let seats = cloudflare
        .adapter
        .preview_seat_reclamation(&current.snapshot)
        .await;
    seats.map(Json).map_err(error::adapter)
}

pub async fn reclaim_seats(
    current: Current,
    cloudflare: Inject<CloudflareSync>,
) -> laravel::Result<Redirect> {
    let revoked = cloudflare
        .adapter
        .reclaim_seats(&current.snapshot)
        .await
        .map_err(error::adapter)?;
    tracing::info!(by = %current.user.user_id, count = revoked.len(), "Access seats reclaimed");
    let message = match revoked.len() {
        1 => "1 seat reclaimed.".to_owned(),
        count => format!("{count} seats reclaimed."),
    };
    inertia::flash("toast", json!({ "type": "success", "message": message }))?;
    Ok(Redirect::back())
}
