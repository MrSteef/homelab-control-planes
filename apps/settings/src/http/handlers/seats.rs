//! Admin: Cloudflare seats.

use homelab_adapters::cloudflare::SeatRevocation;
use homelab_web::{Current, cloudflare::CloudflareSync, error};
use laravel::{inertia, prelude::*};
use serde_json::json;

pub async fn index(
    current: Current,
    cloudflare: Inject<CloudflareSync>,
) -> laravel::Result<Json<Vec<SeatRevocation>>> {
    let seats = cloudflare
        .adapter
        .preview_seat_reclamation(&current.snapshot)
        .await;
    seats.map(Json).map_err(error::adapter)
}

pub async fn reclaim(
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
