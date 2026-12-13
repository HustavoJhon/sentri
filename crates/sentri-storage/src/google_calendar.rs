//! Google Calendar sync persistence: the state of each calendar's sync, the
//! installation id, and applying events read from Google. No OAuth token is
//! stored here.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use sentri_core::CalendarEntry;
use sentri_core::calendar::EventFields;
use sentri_core::calendar_sync::{Known, Reconcile, RemoteEvent, reconcile};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};

use crate::calendar::entry;
use crate::time::{opt_from_db, opt_to_db, to_db};
use crate::{StorageError, Store};

/// What applying a batch of Google events did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Applied {
    pub inserted: usize,
    pub updated: usize,
    pub removed: usize,
    pub conflicts: usize,
    /// Deleted in Google but changed here: kept.
    pub kept_deleted: usize,
    pub unchanged: usize,
}

impl Applied {
    pub const fn changed(&self) -> usize {
        self.inserted + self.updated + self.removed + self.conflicts + self.kept_deleted
    }

    pub const fn add(&mut self, other: Self) {
        self.inserted += other.inserted;
        self.updated += other.updated;
        self.removed += other.removed;
        self.conflicts += other.conflicts;
        self.kept_deleted += other.kept_deleted;
        self.unchanged += other.unchanged;
    }
}

pub(crate) fn snapshot(fields: &EventFields) -> String {
    serde_json::to_string(fields).unwrap_or_default()
}

pub(crate) fn parse_snapshot(
    text: Option<String>,
    column: &'static str,
) -> Result<Option<EventFields>, StorageError> {
    text.map(|t| serde_json::from_str(&t).map_err(|_| StorageError::Corrupt { column, value: t }))
        .transpose()
}

/// A title Google may send empty.
fn title(fields: &EventFields) -> String {
    let t = sentri_core::text::clean(&fields.title, 300);
    if t.is_empty() {
        "(no title)".to_owned()
    } else {
        t
    }
}

/// Binds the editable fields, in the column order of `FIELD_COLUMNS`.
fn bind_fields<'q>(
    q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    f: &'q EventFields,
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    q.bind(title(f))
        .bind(to_db(f.starts_at))
        .bind(opt_to_db(f.ends_at))
        .bind(f.all_day)
        .bind(sentri_core::text::clean_block_opt(
            f.description.as_deref(),
            8000,
        ))
        .bind(sentri_core::text::clean_opt(f.location.as_deref(), 500))
        .bind(f.time_zone.as_deref())
}

/// Binds the link to Google: etag, updated, html link, status, recurring id,
/// editable, snapshot.
fn bind_link<'q>(
    q: sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments>,
    ev: &'q RemoteEvent,
) -> sqlx::query::Query<'q, sqlx::Sqlite, sqlx::sqlite::SqliteArguments> {
    q.bind(ev.etag.as_deref())
        .bind(opt_to_db(ev.updated))
        .bind(ev.html_link.as_deref())
        .bind(ev.status.as_deref())
        .bind(ev.recurring_event_id.as_deref())
        .bind(ev.editable)
        .bind(snapshot(&ev.fields))
}

async fn insert_remote(
    conn: &mut SqliteConnection,
    ev: &RemoteEvent,
    at: DateTime<Utc>,
) -> Result<(), StorageError> {
    let q = sqlx::query(
        "INSERT INTO calendar_entries
            (kind, title, starts_at, ends_at, all_day, notes, location, time_zone,
             google_etag, google_updated, html_link, google_status, recurring_event_id,
             google_editable, google_snapshot,
             origin, google_event_id, google_calendar_id, sync_state,
             created_at, updated_at)
         VALUES ('personal', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                 'google', ?, ?, 'synced', ?, ?)",
    );
    bind_link(bind_fields(q, &ev.fields), ev)
        .bind(&ev.id)
        .bind(&ev.calendar_id)
        .bind(to_db(at))
        .bind(to_db(at))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn update_from_remote(
    conn: &mut SqliteConnection,
    id: i64,
    ev: &RemoteEvent,
    at: DateTime<Utc>,
) -> Result<(), StorageError> {
    let q = sqlx::query(
        "UPDATE calendar_entries SET
            title = ?, starts_at = ?, ends_at = ?, all_day = ?, notes = ?,
            location = ?, time_zone = ?,
            google_etag = ?, google_updated = ?, html_link = ?, google_status = ?,
            recurring_event_id = ?, google_editable = ?, google_snapshot = ?,
            google_calendar_id = ?, sync_state = 'synced', updated_at = ?
         WHERE id = ?",
    );
    bind_link(bind_fields(q, &ev.fields), ev)
        .bind(&ev.calendar_id)
        .bind(to_db(at))
        .bind(id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

async fn apply_one(
    conn: &mut SqliteConnection,
    ev: &RemoteEvent,
    at: DateTime<Utc>,
) -> Result<Applied, StorageError> {
    let row: Option<SqliteRow> =
        sqlx::query("SELECT * FROM calendar_entries WHERE google_event_id = ?")
            .bind(&ev.id)
            .fetch_optional(&mut *conn)
            .await?;
    let local = match &row {
        Some(r) => Some((
            entry(r)?,
            parse_snapshot(r.try_get("google_snapshot")?, "google_snapshot")?,
            r.try_get::<bool, _>("hidden")?,
            r.try_get::<String, _>("origin")?,
        )),
        None => None,
    };
    let decision = reconcile(
        local.as_ref().map(|(e, base, hidden, _)| Known {
            entry: e,
            base: base.as_ref(),
            hidden: *hidden,
        }),
        ev,
    );
    let id = local.as_ref().map(|l| l.0.id);
    let mut out = Applied::default();
    match (decision, id) {
        (Reconcile::Insert, _) => {
            insert_remote(conn, ev, at).await?;
            out.inserted = 1;
        }
        (Reconcile::Update, Some(id)) => {
            update_from_remote(conn, id, ev, at).await?;
            out.updated = 1;
        }
        (Reconcile::Unchanged, Some(id)) => {
            // Keep the latest etag (e.g. only reminders changed in Google) so
            // a later publish is checked against the right version; the
            // snapshot stays as is.
            sqlx::query(
                "UPDATE calendar_entries SET google_etag = ?, google_updated = ?,
                    html_link = ?, google_status = ?
                 WHERE id = ? AND sync_state IN ('synced', 'modified')",
            )
            .bind(ev.etag.as_deref())
            .bind(opt_to_db(ev.updated))
            .bind(ev.html_link.as_deref())
            .bind(ev.status.as_deref())
            .bind(id)
            .execute(&mut *conn)
            .await?;
            out.unchanged = 1;
        }
        (Reconcile::Conflict, Some(id)) => {
            sqlx::query("UPDATE calendar_entries SET sync_state = 'conflict' WHERE id = ?")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            sqlx::query(
                "INSERT INTO calendar_conflicts
                    (entry_id, remote, remote_etag, remote_updated, detected_at)
                 VALUES (?, ?, ?, ?, ?)
                 ON CONFLICT (entry_id) DO UPDATE SET remote = excluded.remote,
                    remote_etag = excluded.remote_etag,
                    remote_updated = excluded.remote_updated",
            )
            .bind(id)
            .bind(snapshot(&ev.fields))
            .bind(ev.etag.as_deref())
            .bind(opt_to_db(ev.updated))
            .bind(to_db(at))
            .execute(&mut *conn)
            .await?;
            out.conflicts = 1;
        }
        (Reconcile::Remove, Some(id)) => {
            let (_, _, hidden, origin) = local.as_ref().ok_or(StorageError::NotFound(id))?;
            if *hidden || origin == "google" {
                sqlx::query("DELETE FROM calendar_entries WHERE id = ?")
                    .bind(id)
                    .execute(&mut *conn)
                    .await?;
            } else {
                // Created in SENTRI: it stays, as a local entry.
                unlink(&mut *conn, id, at).await?;
            }
            out.removed = 1;
        }
        (Reconcile::KeepDeleted, Some(id)) => {
            sqlx::query("UPDATE calendar_entries SET sync_state = 'remote_deleted' WHERE id = ?")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
                .bind(id)
                .execute(&mut *conn)
                .await?;
            out.kept_deleted = 1;
        }
        _ => out.unchanged = 1,
    }
    Ok(out)
}

/// Removes the link to Google, keeping the entry as a local one.
pub(crate) async fn unlink(
    conn: &mut SqliteConnection,
    id: i64,
    at: DateTime<Utc>,
) -> Result<(), StorageError> {
    sqlx::query(
        "UPDATE calendar_entries SET google_event_id = NULL, google_calendar_id = NULL,
            google_etag = NULL, google_updated = NULL, html_link = NULL, google_status = NULL,
            recurring_event_id = NULL, google_editable = 1, google_snapshot = NULL,
            origin = 'local', sync_state = 'local', updated_at = ?
         WHERE id = ?",
    )
    .bind(to_db(at))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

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

/// The Google version of an entry in conflict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EntryConflict {
    pub remote: EventFields,
    pub remote_etag: Option<String>,
    pub remote_updated: Option<DateTime<Utc>>,
    pub detected_at: DateTime<Utc>,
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

    /// Applies events read from Google (one page) in one transaction.
    pub async fn apply_remote_events(
        &self,
        events: &[RemoteEvent],
        at: DateTime<Utc>,
    ) -> Result<Applied, StorageError> {
        let mut tx = self.write_tx().await?;
        let mut total = Applied::default();
        for ev in events {
            total.add(apply_one(&mut tx, ev, at).await?);
        }
        tx.commit().await?;
        Ok(total)
    }

    /// After a full sync of `window`: linked entries of the calendar inside
    /// the window that Google no longer listed were deleted there.
    pub async fn sweep_missing_events(
        &self,
        calendar_id: &str,
        seen: &HashSet<String>,
        window: (DateTime<Utc>, DateTime<Utc>),
        at: DateTime<Utc>,
    ) -> Result<Applied, StorageError> {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT google_event_id FROM calendar_entries
             WHERE google_calendar_id = ? AND google_event_id IS NOT NULL
               AND starts_at >= ? AND starts_at < ?",
        )
        .bind(calendar_id)
        .bind(to_db(window.0))
        .bind(to_db(window.1))
        .fetch_all(&self.pool)
        .await?;
        let gone: Vec<RemoteEvent> = ids
            .into_iter()
            .filter(|id| !seen.contains(id))
            .map(|id| RemoteEvent {
                calendar_id: calendar_id.to_owned(),
                id,
                cancelled: true,
                status: Some("cancelled".into()),
                fields: EventFields::default(),
                etag: None,
                updated: None,
                html_link: None,
                recurring_event_id: None,
                editable: true,
            })
            .collect();
        self.apply_remote_events(&gone, at).await
    }

    /// One visible entry.
    pub async fn calendar_entry(&self, id: i64) -> Result<CalendarEntry, StorageError> {
        let row = sqlx::query("SELECT * FROM calendar_entries WHERE id = ? AND hidden = 0")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StorageError::NotFound(id))?;
        entry(&row)
    }

    /// Entries waiting for a decision or a publish: changed here, in
    /// conflict, or deleted in Google.
    pub async fn pending_entries(&self) -> Result<Vec<CalendarEntry>, StorageError> {
        let rows = sqlx::query(
            "SELECT * FROM calendar_entries
             WHERE hidden = 0 AND sync_state IN ('modified', 'conflict', 'remote_deleted')
             ORDER BY starts_at, id",
        )
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(entry).collect()
    }

    /// Gives a local entry the Google id it will be published with, before
    /// sending it: a retry after an interruption reuses the same id, so it
    /// cannot create a duplicate. An entry already linked keeps its link.
    pub async fn reserve_google_event(
        &self,
        id: i64,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<CalendarEntry, StorageError> {
        sqlx::query(
            "UPDATE calendar_entries SET google_event_id = ?, google_calendar_id = ?
             WHERE id = ? AND google_event_id IS NULL",
        )
        .bind(event_id)
        .bind(calendar_id)
        .bind(id)
        .execute(&self.pool)
        .await?;
        self.calendar_entry(id).await
    }

    /// Records the event Google stored after a publish or update you
    /// confirmed: the entry is now in sync with that version.
    pub async fn mark_published(
        &self,
        id: i64,
        ev: &RemoteEvent,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let q = sqlx::query(
            "UPDATE calendar_entries SET
                google_etag = ?, google_updated = ?, html_link = ?, google_status = ?,
                recurring_event_id = ?, google_editable = ?, google_snapshot = ?,
                google_event_id = ?, google_calendar_id = ?, sync_state = 'synced',
                updated_at = ?
             WHERE id = ?",
        );
        bind_link(q, ev)
            .bind(&ev.id)
            .bind(&ev.calendar_id)
            .bind(to_db(at))
            .bind(id)
            .execute(&self.pool)
            .await?;
        sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
            .bind(id)
            .execute(&self.pool)
            .await?;
        self.calendar_entry(id).await
    }

    /// The Google version kept for an entry in conflict.
    pub async fn entry_conflict(&self, id: i64) -> Result<Option<EntryConflict>, StorageError> {
        let Some(row) = sqlx::query("SELECT * FROM calendar_conflicts WHERE entry_id = ?")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
        else {
            return Ok(None);
        };
        Ok(Some(EntryConflict {
            remote: parse_snapshot(row.try_get("remote")?, "remote")?.unwrap_or_default(),
            remote_etag: row.try_get("remote_etag")?,
            remote_updated: opt_from_db(row.try_get("remote_updated")?, "remote_updated")?,
            detected_at: crate::time::from_db(row.try_get("detected_at")?, "detected_at")?,
        }))
    }

    /// Settles a conflict with the fields you chose. Nothing is sent to
    /// Google: when the result differs from Google's version the entry is
    /// left "modified" (checked against Google's current version), ready
    /// for a publish you confirm.
    pub async fn resolve_conflict(
        &self,
        id: i64,
        chosen: &EventFields,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let conflict = self
            .entry_conflict(id)
            .await?
            .ok_or_else(|| StorageError::Invalid("this entry has no conflict".into()))?;
        let state = if *chosen == conflict.remote {
            "synced"
        } else {
            "modified"
        };
        let mut tx = self.write_tx().await?;
        let q = sqlx::query(
            "UPDATE calendar_entries SET
                title = ?, starts_at = ?, ends_at = ?, all_day = ?, notes = ?,
                location = ?, time_zone = ?,
                google_etag = ?, google_updated = ?, google_snapshot = ?,
                sync_state = ?, updated_at = ?
             WHERE id = ?",
        );
        bind_fields(q, chosen)
            .bind(conflict.remote_etag.as_deref())
            .bind(opt_to_db(conflict.remote_updated))
            .bind(snapshot(&conflict.remote))
            .bind(state)
            .bind(to_db(at))
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        self.calendar_entry(id).await
    }

    /// Keeps an entry only in SENTRI, dropping its link to Google (for an
    /// entry deleted there, or one you no longer want to sync).
    pub async fn unlink_entry(
        &self,
        id: i64,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let mut tx = self.write_tx().await?;
        unlink(&mut tx, id, at).await?;
        tx.commit().await?;
        self.calendar_entry(id).await
    }

    /// Removes an entry for good (after it was deleted in Google too).
    pub async fn purge_entry(&self, id: i64) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM calendar_entries WHERE id = ?")
            .bind(id)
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
