//! Applies `maintenance.presence_history_retention_days`.

use std::{sync::Arc, time::Duration};

use tokio::time::{MissedTickBehavior, interval};

use crate::{App, Error};

const INTERVAL: Duration = Duration::from_hours(1);
const DAY: i64 = 24 * 60 * 60;

/// Deletes the events that are too old; returns how many. The setting is read
/// again each time.
///
/// # Errors
///
/// If the state or the database cannot be read.
pub async fn prune(app: &App) -> Result<u64, Error> {
    let snapshot = app.repo.read_snapshot().await?;
    let maintenance = &snapshot.state.system.maintenance;
    let Some(days) = maintenance.presence_history_retention_days else {
        return Ok(0);
    };
    let cutoff = app
        .now()
        .saturating_sub(i64::from(days).saturating_mul(DAY));
    Ok(app.store.prune_events(cutoff).await?)
}

/// Prunes now and then every hour. Errors are logged and tried again.
pub async fn run(app: Arc<App>) {
    let mut ticks = interval(INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        match prune(&app).await {
            Ok(0) => {}
            Ok(count) => tracing::info!("deleted {count} old presence events"),
            Err(error) => tracing::error!("cannot delete old presence events: {error}"),
        }
    }
}
