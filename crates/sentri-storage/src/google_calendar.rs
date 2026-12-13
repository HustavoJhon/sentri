//! Google Calendar sync persistence: the state of each calendar's sync, the
//! installation id, and applying events read from Google. No OAuth token is
//! stored here.

use chrono::{DateTime, Utc};
use sqlx::Row;

use crate::time::{opt_from_db, opt_to_db, to_db};
use crate::{StorageError, Store};

/// Sync state of one Google calendar.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CalendarSync {
    pub calendar_id: String,
    /// Cursor of the incremental sync (`None`: the next sync is a full one).
    pub sync_token: Option<String>,
    /// Range of the last full sync.
    pub window: Option<(DateTime<Utc>, DateTime<Utc>)>,
    pub last_attempt_at: Option<DateTime<Utc>>,
    pub last_success_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub failures: i64,
    pub retry_at: Option<DateTime<Utc>>,
}

impl CalendarSync {
    pub fn backing_off(&self, now: DateTime<Utc>) -> bool {
        self.retry_at.is_some_and(|t| t > now)
    }
}

impl Store {
    /// The value stored under `key`, storing `value` first when missing.
    pub async fn meta_or_insert(&self, key: &str, value: &str) -> Result<String, StorageError> {
        sqlx::query("INSERT INTO app_meta (key, value) VALUES (?, ?) ON CONFLICT (key) DO NOTHING")
            .bind(key)
            .bind(value)
            .execute(&self.pool)
            .await?;
        Ok(
            sqlx::query_scalar("SELECT value FROM app_meta WHERE key = ?")
                .bind(key)
                .fetch_one(&self.pool)
                .await?,
        )
    }

    /// Sync state of a calendar (default when never synced).
    pub async fn calendar_sync(&self, calendar_id: &str) -> Result<CalendarSync, StorageError> {
        let Some(row) = sqlx::query("SELECT * FROM google_calendars WHERE calendar_id = ?")
            .bind(calendar_id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(CalendarSync {
                calendar_id: calendar_id.to_owned(),
                ..CalendarSync::default()
            });
        };
        let from = opt_from_db(row.try_get("window_from")?, "window_from")?;
        let to = opt_from_db(row.try_get("window_to")?, "window_to")?;
        Ok(CalendarSync {
            calendar_id: calendar_id.to_owned(),
            sync_token: row.try_get("sync_token")?,
            window: from.zip(to),
            last_attempt_at: opt_from_db(row.try_get("last_attempt_at")?, "last_attempt_at")?,
            last_success_at: opt_from_db(row.try_get("last_success_at")?, "last_success_at")?,
            last_error: row.try_get("last_error")?,
            failures: row.try_get("failures")?,
            retry_at: opt_from_db(row.try_get("retry_at")?, "retry_at")?,
        })
    }

    /// Records a finished sync: the new cursor, and the window when it was a
    /// full sync.
    pub async fn save_calendar_synced(
        &self,
        calendar_id: &str,
        sync_token: Option<&str>,
        window: Option<(DateTime<Utc>, DateTime<Utc>)>,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO google_calendars
                (calendar_id, sync_token, window_from, window_to, last_attempt_at,
                 last_success_at, last_error, failures, retry_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, NULL, 0, NULL)
             ON CONFLICT (calendar_id) DO UPDATE SET
                sync_token = excluded.sync_token,
                window_from = COALESCE(excluded.window_from, window_from),
                window_to = COALESCE(excluded.window_to, window_to),
                last_attempt_at = excluded.last_attempt_at,
                last_success_at = excluded.last_success_at,
                last_error = NULL, failures = 0, retry_at = NULL",
        )
        .bind(calendar_id)
        .bind(sync_token)
        .bind(opt_to_db(window.map(|w| w.0)))
        .bind(opt_to_db(window.map(|w| w.1)))
        .bind(to_db(at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a failed sync. The cursor is kept unless `reset_token` (Google
    /// answered 410: a full sync is needed).
    pub async fn save_calendar_failed(
        &self,
        calendar_id: &str,
        error: &str,
        retry_at: Option<DateTime<Utc>>,
        reset_token: bool,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO google_calendars
                (calendar_id, last_attempt_at, last_error, failures, retry_at)
             VALUES (?1, ?2, ?3, 1, ?4)
             ON CONFLICT (calendar_id) DO UPDATE SET
                sync_token = CASE WHEN ?5 THEN NULL ELSE sync_token END,
                last_attempt_at = excluded.last_attempt_at,
                last_error = excluded.last_error,
                failures = failures + 1,
                retry_at = excluded.retry_at",
        )
        .bind(calendar_id)
        .bind(to_db(at))
        .bind(sentri_core::text::clean(error, 500))
        .bind(opt_to_db(retry_at))
        .bind(reset_token)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Forgets every calendar's sync state (after disconnecting).
    pub async fn reset_calendar_sync(&self) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM google_calendars")
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
