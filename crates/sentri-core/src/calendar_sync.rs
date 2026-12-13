//! What to do with an event read from Google Calendar, given the local copy.
//!
//! The rule is conservative: Google only overwrites a local entry that was
//! not changed here, a local change is never sent automatically, and when
//! both sides changed both versions are kept for you to choose.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::calendar::{CalendarEntry, EventFields, SyncState};

/// An event as Google Calendar returned it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEvent {
    pub calendar_id: String,
    pub id: String,
    /// Deleted in Google (`status: cancelled`).
    pub cancelled: bool,
    /// `confirmed` or `tentative`.
    pub status: Option<String>,
    pub fields: EventFields,
    pub etag: Option<String>,
    pub updated: Option<DateTime<Utc>>,
    pub html_link: Option<String>,
    pub recurring_event_id: Option<String>,
    /// You organize it (false for invitations).
    pub editable: bool,
}

/// The local side of a known event.
#[derive(Debug, Clone, Copy)]
pub struct Known<'a> {
    pub entry: &'a CalendarEntry,
    /// Fields as last seen in Google.
    pub base: Option<&'a EventFields>,
    /// Deleted here, kept so a sync does not bring it back.
    pub hidden: bool,
}

/// The decision for one remote event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconcile {
    /// New in Google: import it.
    Insert,
    /// Changed only in Google (or both sides now agree): take Google's
    /// version.
    Update,
    /// Nothing to do.
    Unchanged,
    /// Changed on both sides: keep both versions until you choose.
    Conflict,
    /// Deleted in Google and unchanged here: an imported entry is removed,
    /// an entry created in SENTRI is kept as local only.
    Remove,
    /// Deleted in Google but changed here: keep it, marked.
    KeepDeleted,
    /// Not relevant (an unknown deleted event, or one you deleted here).
    Ignore,
}

/// Decides what a remote event does to the local copy.
pub fn reconcile(local: Option<Known<'_>>, remote: &RemoteEvent) -> Reconcile {
    let Some(known) = local else {
        return if remote.cancelled {
            Reconcile::Ignore
        } else {
            Reconcile::Insert
        };
    };
    if known.hidden {
        return if remote.cancelled {
            Reconcile::Remove
        } else {
            Reconcile::Ignore
        };
    }
    let entry = known.entry;
    let same_version = entry
        .google
        .as_ref()
        .and_then(|g| g.etag.as_deref())
        .is_some_and(|etag| remote.etag.as_deref() == Some(etag));
    let agrees = entry.fields() == remote.fields;
    match entry.sync_state {
        SyncState::Synced if remote.cancelled => Reconcile::Remove,
        SyncState::Synced | SyncState::Modified if same_version => Reconcile::Unchanged,
        SyncState::Synced => Reconcile::Update,
        SyncState::Modified | SyncState::Conflict if remote.cancelled => Reconcile::KeepDeleted,
        SyncState::RemoteDeleted if remote.cancelled => Reconcile::Unchanged,
        // Published from here but never confirmed, and gone: nothing to do.
        SyncState::Local if remote.cancelled => Reconcile::Ignore,
        // Both sides say the same (also an interrupted insert that did
        // reach Google): nothing left to choose.
        SyncState::Modified | SyncState::Conflict | SyncState::Local if agrees => Reconcile::Update,
        // Google changed only what was not touched here.
        SyncState::Modified if known.base.is_some_and(|b| *b == remote.fields) => {
            Reconcile::Unchanged
        }
        // Changed on both sides, or restored in Google after you kept a
        // changed copy.
        SyncState::Modified | SyncState::Conflict | SyncState::RemoteDeleted | SyncState::Local => {
            Reconcile::Conflict
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::{GoogleLink, Origin};

    fn fields(title: &str) -> EventFields {
        EventFields {
            title: title.into(),
            starts_at: DateTime::from_timestamp(1_800_000_000, 0).unwrap(),
            ..EventFields::default()
        }
    }

    fn entry(state: SyncState, title: &str, etag: &str) -> CalendarEntry {
        let f = fields(title);
        CalendarEntry {
            id: 1,
            opportunity_id: None,
            kind: crate::EntryKind::Personal,
            title: f.title,
            starts_at: f.starts_at,
            ends_at: None,
            all_day: false,
            notes: None,
            location: None,
            time_zone: None,
            origin: Origin::Google,
            google: Some(GoogleLink {
                calendar_id: "primary".into(),
                event_id: "e1".into(),
                etag: Some(etag.into()),
                editable: true,
                ..GoogleLink::default()
            }),
            sync_state: state,
            date_source: None,
        }
    }

    fn remote(title: &str, etag: &str, cancelled: bool) -> RemoteEvent {
        RemoteEvent {
            calendar_id: "primary".into(),
            id: "e1".into(),
            cancelled,
            status: Some("confirmed".into()),
            fields: fields(title),
            etag: Some(etag.into()),
            updated: None,
            html_link: None,
            recurring_event_id: None,
            editable: true,
        }
    }

    fn known<'a>(e: &'a CalendarEntry, base: Option<&'a EventFields>) -> Known<'a> {
        Known {
            entry: e,
            base,
            hidden: false,
        }
    }

    #[test]
    fn new_and_unknown_deleted_events() {
        assert_eq!(reconcile(None, &remote("A", "1", false)), Reconcile::Insert);
        assert_eq!(reconcile(None, &remote("A", "1", true)), Reconcile::Ignore);
    }

    #[test]
    fn remote_changes_apply_only_to_unchanged_entries() {
        let synced = entry(SyncState::Synced, "A", "1");
        assert_eq!(
            reconcile(Some(known(&synced, None)), &remote("A", "1", false)),
            Reconcile::Unchanged,
            "same etag"
        );
        assert_eq!(
            reconcile(Some(known(&synced, None)), &remote("B", "2", false)),
            Reconcile::Update
        );
        assert_eq!(
            reconcile(Some(known(&synced, None)), &remote("A", "2", true)),
            Reconcile::Remove
        );
    }

    #[test]
    fn both_sides_changed_is_a_conflict() {
        let modified = entry(SyncState::Modified, "Local title", "1");
        let base = fields("A");
        assert_eq!(
            reconcile(
                Some(known(&modified, Some(&base))),
                &remote("Remote title", "2", false)
            ),
            Reconcile::Conflict
        );
        // Only the etag moved (e.g. a reminder changed in Google).
        assert_eq!(
            reconcile(
                Some(known(&modified, Some(&base))),
                &remote("A", "2", false)
            ),
            Reconcile::Unchanged,
            "the local change is kept for publishing"
        );
        // Both sides wrote the same thing.
        assert_eq!(
            reconcile(
                Some(known(&modified, Some(&base))),
                &remote("Local title", "2", false)
            ),
            Reconcile::Update
        );
        // Deleted in Google, changed here: kept.
        assert_eq!(
            reconcile(Some(known(&modified, Some(&base))), &remote("A", "2", true)),
            Reconcile::KeepDeleted
        );
    }

    #[test]
    fn locally_deleted_and_interrupted_publishing() {
        let synced = entry(SyncState::Synced, "A", "1");
        let hidden = Some(Known {
            entry: &synced,
            base: None,
            hidden: true,
        });
        assert_eq!(
            reconcile(hidden, &remote("B", "2", false)),
            Reconcile::Ignore
        );
        assert_eq!(
            reconcile(hidden, &remote("B", "2", true)),
            Reconcile::Remove
        );

        let pending = entry(SyncState::Local, "A", "");
        assert_eq!(
            reconcile(Some(known(&pending, None)), &remote("A", "1", false)),
            Reconcile::Update,
            "the interrupted insert did reach Google"
        );
        let deleted = entry(SyncState::RemoteDeleted, "A", "1");
        assert_eq!(
            reconcile(Some(known(&deleted, None)), &remote("A", "3", false)),
            Reconcile::Conflict,
            "restored in Google"
        );
    }
}
