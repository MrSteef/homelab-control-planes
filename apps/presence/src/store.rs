//! The `SQLite` database.

use std::path::Path;

use homelab_adapters::presence::{Heartbeat, TargetType};
use sqlx::{
    Row, SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqliteRow, SqliteSynchronous},
};

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

/// The last time a user was seen on one device or web app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sighting {
    pub user_id: String,
    pub target_id: String,
    pub last_seen_at: i64,
    pub device_commit_sha: Option<String>,
}

fn sighting(row: &SqliteRow) -> Result<Sighting, sqlx::Error> {
    Ok(Sighting {
        user_id: row.try_get("user_id")?,
        target_id: row.try_get("target_id")?,
        last_seen_at: row.try_get("last_seen_at")?,
        device_commit_sha: row.try_get("device_commit_sha")?,
    })
}

impl Store {
    /// Opens or creates the database and applies the migrations.
    ///
    /// # Errors
    ///
    /// If the file cannot be opened or a migration fails.
    pub async fn open(path: &Path) -> Result<Self, sqlx::Error> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            // Safe with WAL; a power cut can only lose the last heartbeats.
            .synchronous(SqliteSynchronous::Normal);
        let pool = SqlitePool::connect_with(options).await?;
        sqlx::migrate!().run(&pool).await?;
        Ok(Self { pool })
    }

    #[must_use]
    pub const fn pool(&self) -> &SqlitePool {
        &self.pool
    }

    /// # Errors
    ///
    /// If the database refuses.
    pub async fn record(&self, heartbeat: &Heartbeat, now: i64) -> Result<(), sqlx::Error> {
        let target_type = heartbeat.target_type.as_str();
        let mut transaction = self.pool.begin().await?;
        // A heartbeat without a commit does not erase the one known before.
        sqlx::query(
            "INSERT INTO presence_latest
                 (user_id, target_type, target_id, last_seen_at, device_commit_sha)
             VALUES (?, ?, ?, ?, ?)
             ON CONFLICT (user_id, target_type, target_id) DO UPDATE SET
                 last_seen_at = max(last_seen_at, excluded.last_seen_at),
                 device_commit_sha = coalesce(excluded.device_commit_sha, device_commit_sha)",
        )
        .bind(heartbeat.user_id.as_str())
        .bind(target_type)
        .bind(&heartbeat.target_id)
        .bind(now)
        .bind(&heartbeat.device_commit_sha)
        .execute(&mut *transaction)
        .await?;
        sqlx::query(
            "INSERT INTO presence_events (user_id, target_type, target_id, seen_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(heartbeat.user_id.as_str())
        .bind(target_type)
        .bind(&heartbeat.target_id)
        .bind(now)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await
    }

    /// Of all users, latest first.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub async fn sightings(&self, target_type: TargetType) -> Result<Vec<Sighting>, sqlx::Error> {
        let rows = sqlx::query(
            "SELECT * FROM presence_latest WHERE target_type = ?
             ORDER BY last_seen_at DESC, target_id",
        )
        .bind(target_type.as_str())
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(sighting).collect()
    }

    /// Deletes history from before `cutoff`. The latest sightings are kept.
    ///
    /// # Errors
    ///
    /// If the database refuses.
    pub async fn prune_events(&self, cutoff: i64) -> Result<u64, sqlx::Error> {
        let result = sqlx::query("DELETE FROM presence_events WHERE seen_at < ?")
            .bind(cutoff)
            .execute(&self.pool)
            .await?;
        Ok(result.rows_affected())
    }
}
