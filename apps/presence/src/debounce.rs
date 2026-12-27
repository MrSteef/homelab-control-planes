use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard, PoisonError},
};

use homelab_adapters::presence::{Heartbeat, TargetType};

/// Heartbeats this soon after a recorded one are ignored.
pub const DEBOUNCE_SECONDS: i64 = 60;

type Key = (String, TargetType, String);

/// Remembers when each `(user_id, target_type, target_id)` was last recorded.
#[derive(Default)]
pub struct Debounce {
    recorded: Mutex<HashMap<Key, i64>>,
}

fn key(heartbeat: &Heartbeat) -> Key {
    (
        heartbeat.user_id.to_string(),
        heartbeat.target_type,
        heartbeat.target_id.clone(),
    )
}

impl Debounce {
    /// Claims the right to record this heartbeat. Of several at the same time,
    /// one gets it.
    pub fn claim(&self, heartbeat: &Heartbeat, now: i64) -> bool {
        let is_fresh = |at: i64| (0..DEBOUNCE_SECONDS).contains(&now.saturating_sub(at));
        let mut recorded = self.lock();
        recorded.retain(|_, at| is_fresh(*at));
        let key = key(heartbeat);
        let claimed = !recorded.contains_key(&key);
        if claimed {
            recorded.insert(key, now);
        }
        claimed
    }

    /// Gives a claim back when recording failed, so that a retry can succeed.
    pub fn release(&self, heartbeat: &Heartbeat) {
        self.lock().remove(&key(heartbeat));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Key, i64>> {
        self.recorded.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
