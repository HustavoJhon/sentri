//! Calendar entries: local ones, events imported from Google Calendar and
//! local entries published there. Nothing here talks to Google; the sync
//! state columns record what the app layer did.

use chrono::{DateTime, Utc};
use sentri_core::calendar::{DateSource, GoogleLink, Origin, SyncState, schedulable_dates};
use sentri_core::{Action, CalendarEntry, EntryKind, FeedItem, OpportunityId};
use sqlx::Row;
use sqlx::sqlite::SqliteRow;

use crate::rows::{FEED_COLUMNS, FEED_FROM, feed_item};
use crate::time::{from_db, opt_from_db, to_db};
use crate::{StorageError, Store};

/// Fields to create or update an entry.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NewEntry {
    pub kind: EntryKind,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub all_day: bool,
    /// Description.
    pub notes: Option<String>,
    pub location: Option<String>,
    /// IANA zone the times were written in.
    pub time_zone: Option<String>,
}

fn parsed<T>(
    value: Option<String>,
    column: &'static str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, StorageError> {
    value
        .map(|v| parse(&v).ok_or(StorageError::Corrupt { column, value: v }))
        .transpose()
}

fn google_link(row: &SqliteRow) -> Result<Option<GoogleLink>, StorageError> {
    let event: Option<String> = row.try_get("google_event_id")?;
    let calendar: Option<String> = row.try_get("google_calendar_id")?;
    let (Some(event_id), Some(calendar_id)) = (event, calendar) else {
        return Ok(None);
    };
    Ok(Some(GoogleLink {
        calendar_id,
        event_id,
        etag: row.try_get("google_etag")?,
        updated: opt_from_db(row.try_get("google_updated")?, "google_updated")?,
        html_link: row.try_get("html_link")?,
        status: row.try_get("google_status")?,
        recurring_event_id: row.try_get("recurring_event_id")?,
        editable: row.try_get("google_editable")?,
    }))
}

pub(crate) fn entry(row: &SqliteRow) -> Result<CalendarEntry, StorageError> {
    let kind: String = row.try_get("kind")?;
    Ok(CalendarEntry {
        id: row.try_get("id")?,
        opportunity_id: row.try_get("opportunity_id")?,
        kind: EntryKind::from_db(&kind).ok_or(StorageError::Corrupt {
            column: "kind",
            value: kind.clone(),
        })?,
        title: row.try_get("title")?,
        starts_at: from_db(row.try_get("starts_at")?, "starts_at")?,
        ends_at: opt_from_db(row.try_get("ends_at")?, "ends_at")?,
        all_day: row.try_get("all_day")?,
        notes: row.try_get("notes")?,
        location: row.try_get("location")?,
        time_zone: row.try_get("time_zone")?,
        origin: parsed(row.try_get("origin")?, "origin", Origin::parse)?.unwrap_or_default(),
        google: google_link(row)?,
        sync_state: parsed(row.try_get("sync_state")?, "sync_state", SyncState::parse)?
            .unwrap_or_default(),
        date_source: parsed(
            row.try_get("date_source")?,
            "date_source",
            DateSource::parse,
        )?,
    })
}

/// A new or edited entry, cleaned and checked.
pub(crate) struct Clean {
    pub title: String,
    pub notes: Option<String>,
    pub location: Option<String>,
    pub time_zone: Option<String>,
}

pub(crate) fn validate(new: &NewEntry) -> Result<Clean, StorageError> {
    let title = sentri_core::text::clean(&new.title, 300);
    if title.is_empty() {
        return Err(StorageError::Invalid("calendar entry needs a title".into()));
    }
    if new.ends_at.is_some_and(|end| end < new.starts_at) {
        return Err(StorageError::Invalid(
            "an entry cannot end before it starts".into(),
        ));
    }
    let time_zone = match new.time_zone.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(name) => Some(
            sentri_core::zone::parse(name)
                .map_err(|e| StorageError::Invalid(e.to_string()))?
                .name()
                .to_owned(),
        ),
    };
    Ok(Clean {
        title,
        notes: sentri_core::text::clean_block_opt(new.notes.as_deref(), 8000),
        location: sentri_core::text::clean_opt(new.location.as_deref(), 500),
        time_zone,
    })
}

impl Store {
    /// Adds every date of an opportunity (event, course start/end, deadline)
    /// to the calendar. Existing entries are kept, so repeating it never
    /// creates duplicates. Returns the entries of that opportunity.
    pub async fn schedule_opportunity(
        &self,
        id: OpportunityId,
        at: DateTime<Utc>,
    ) -> Result<Vec<CalendarEntry>, StorageError> {
        let item = self.get(id).await?;
        let dates = schedulable_dates(&item.opportunity);
        if dates.is_empty() {
            return Err(StorageError::Invalid(
                "this opportunity has no date; add one with Edit first".into(),
            ));
        }
        let mut tx = self.write_tx().await?;
        let mut created = 0;
        for (kind, date) in dates {
            let result = sqlx::query(
                "INSERT INTO calendar_entries
                    (opportunity_id, kind, title, starts_at, all_day, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT (opportunity_id, kind) WHERE opportunity_id IS NOT NULL
                 DO NOTHING",
            )
            .bind(id.0)
            .bind(kind.as_str())
            .bind(&item.opportunity.title)
            .bind(to_db(date))
            .bind(sentri_core::dates::is_all_day(date))
            .bind(to_db(at))
            .bind(to_db(at))
            .execute(&mut *tx)
            .await?;
            created += result.rows_affected();
        }
        if created > 0 {
            sqlx::query(
                "INSERT INTO interaction_events (opportunity_id, action, at) VALUES (?, ?, ?)",
            )
            .bind(id.0)
            .bind(Action::Scheduled.as_db())
            .bind(to_db(at))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        let rows = sqlx::query(
            "SELECT * FROM calendar_entries WHERE opportunity_id = ? ORDER BY starts_at",
        )
        .bind(id.0)
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(entry).collect()
    }

    /// Saves the event you reviewed for an opportunity. One entry per
    /// opportunity and kind: saving again updates it (an entry already in
    /// Google becomes "modified", sent only when you publish).
    pub async fn save_opportunity_entry(
        &self,
        id: OpportunityId,
        new: &NewEntry,
        date_source: DateSource,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let clean = validate(new)?;
        self.get(id).await?;
        let mut tx = self.write_tx().await?;
        let existed: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM calendar_entries WHERE opportunity_id = ? AND kind = ?)",
        )
        .bind(id.0)
        .bind(new.kind.as_str())
        .fetch_one(&mut *tx)
        .await?;
        let row = sqlx::query(
            "INSERT INTO calendar_entries
                (opportunity_id, kind, title, starts_at, ends_at, all_day, notes, location,
                 time_zone, date_source, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
             ON CONFLICT (opportunity_id, kind) WHERE opportunity_id IS NOT NULL DO UPDATE SET
                title = excluded.title, starts_at = excluded.starts_at,
                ends_at = excluded.ends_at, all_day = excluded.all_day, notes = excluded.notes,
                location = excluded.location, time_zone = excluded.time_zone,
                date_source = excluded.date_source, hidden = 0,
                sync_state = CASE sync_state WHEN 'synced' THEN 'modified' ELSE sync_state END,
                updated_at = excluded.updated_at
             RETURNING *",
        )
        .bind(id.0)
        .bind(new.kind.as_str())
        .bind(clean.title)
        .bind(to_db(new.starts_at))
        .bind(new.ends_at.map(to_db))
        .bind(new.all_day)
        .bind(clean.notes)
        .bind(clean.location)
        .bind(clean.time_zone)
        .bind(date_source.as_str())
        .bind(to_db(at))
        .bind(to_db(at))
        .fetch_one(&mut *tx)
        .await?;
        if !existed {
            sqlx::query(
                "INSERT INTO interaction_events (opportunity_id, action, at) VALUES (?, ?, ?)",
            )
            .bind(id.0)
            .bind(Action::Scheduled.as_db())
            .bind(to_db(at))
            .execute(&mut *tx)
            .await?;
        }
        let saved = entry(&row)?;
        tx.commit().await?;
        Ok(saved)
    }

    pub async fn create_entry(
        &self,
        new: &NewEntry,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let clean = validate(new)?;
        let row = sqlx::query(
            "INSERT INTO calendar_entries
                (kind, title, starts_at, ends_at, all_day, notes, location, time_zone,
                 created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING *",
        )
        .bind(new.kind.as_str())
        .bind(clean.title)
        .bind(to_db(new.starts_at))
        .bind(new.ends_at.map(to_db))
        .bind(new.all_day)
        .bind(clean.notes)
        .bind(clean.location)
        .bind(clean.time_zone)
        .bind(to_db(at))
        .bind(to_db(at))
        .fetch_one(&self.pool)
        .await?;
        entry(&row)
    }

    pub async fn update_entry(
        &self,
        id: i64,
        new: &NewEntry,
        at: DateTime<Utc>,
    ) -> Result<CalendarEntry, StorageError> {
        let clean = validate(new)?;
        let read_only: Option<bool> = sqlx::query_scalar(
            "SELECT google_calendar_id IS NOT NULL AND google_editable = 0
             FROM calendar_entries WHERE id = ? AND hidden = 0",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        match read_only {
            None => return Err(StorageError::NotFound(id)),
            Some(true) => {
                return Err(StorageError::Invalid(
                    "this event is organized by someone else; change it in Google Calendar".into(),
                ));
            }
            Some(false) => {}
        }
        // An entry synced with Google becomes "modified": the change stays
        // here until you publish it.
        let row = sqlx::query(
            "UPDATE calendar_entries SET kind = ?, title = ?, starts_at = ?, ends_at = ?,
                all_day = ?, notes = ?, location = ?, time_zone = ?, updated_at = ?,
                sync_state = CASE sync_state WHEN 'synced' THEN 'modified' ELSE sync_state END
             WHERE id = ? RETURNING *",
        )
        .bind(new.kind.as_str())
        .bind(clean.title)
        .bind(to_db(new.starts_at))
        .bind(new.ends_at.map(to_db))
        .bind(new.all_day)
        .bind(clean.notes)
        .bind(clean.location)
        .bind(clean.time_zone)
        .bind(to_db(at))
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or(StorageError::NotFound(id))?;
        entry(&row)
    }

    /// Deletes an entry here. An entry that exists in Google is only hidden:
    /// deleting it here never deletes it there, and hiding keeps a sync from
    /// bringing it back.
    pub async fn delete_entry(&self, id: i64) -> Result<(), StorageError> {
        let result = sqlx::query(
            "UPDATE calendar_entries SET hidden = 1
             WHERE id = ? AND hidden = 0 AND google_event_id IS NOT NULL
               AND sync_state <> 'local'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        if result.rows_affected() == 1 {
            sqlx::query("DELETE FROM calendar_conflicts WHERE entry_id = ?")
                .bind(id)
                .execute(&self.pool)
                .await?;
            return Ok(());
        }
        let result = sqlx::query("DELETE FROM calendar_entries WHERE id = ? AND hidden = 0")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(StorageError::NotFound(id));
        }
        Ok(())
    }

    /// Entries starting in `[from, to)`.
    pub async fn entries_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<CalendarEntry>, StorageError> {
        let rows = sqlx::query(
            "SELECT * FROM calendar_entries
             WHERE hidden = 0 AND starts_at >= ? AND starts_at < ?
             ORDER BY starts_at, id",
        )
        .bind(to_db(from))
        .bind(to_db(to))
        .fetch_all(&self.pool)
        .await?;
        rows.iter().map(entry).collect()
    }

    /// Non-dismissed opportunities with any date in `[from, to)`, to show
    /// as suggestions next to scheduled entries.
    pub async fn dated_between(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<FeedItem>, StorageError> {
        let sql = format!(
            "SELECT {FEED_COLUMNS}{FEED_FROM}
             WHERE COALESCE(i.dismissed, 0) = 0 AND (
                (o.starts_at >= ?1 AND o.starts_at < ?2) OR
                (o.deadline >= ?1 AND o.deadline < ?2) OR
                (o.ends_at >= ?1 AND o.ends_at < ?2))"
        );
        // Built only from crate constants; values are bound.
        let rows = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(to_db(from))
            .bind(to_db(to))
            .fetch_all(&self.pool)
            .await?;
        rows.iter().map(feed_item).collect()
    }
}
