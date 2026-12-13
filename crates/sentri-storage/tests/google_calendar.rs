//! Google Calendar sync persistence (migration 0011).

mod common;

use chrono::Duration;
use common::now;
use sentri_storage::Store;

#[tokio::test]
async fn installation_id_is_created_once() {
    let store = Store::in_memory().await.unwrap();
    let first = store.meta_or_insert("installation", "abc").await.unwrap();
    let again = store.meta_or_insert("installation", "xyz").await.unwrap();
    assert_eq!(first, "abc");
    assert_eq!(again, "abc", "kept");
}

#[tokio::test]
async fn sync_state_records_cursor_errors_and_410() {
    let store = Store::in_memory().await.unwrap();
    let fresh = store.calendar_sync("primary").await.unwrap();
    assert_eq!(fresh.sync_token, None);
    assert_eq!(fresh.failures, 0);

    let window = (now() - Duration::days(30), now() + Duration::days(365));
    store
        .save_calendar_synced("primary", Some("tok-1"), Some(window), now())
        .await
        .unwrap();
    let synced = store.calendar_sync("primary").await.unwrap();
    assert_eq!(synced.sync_token.as_deref(), Some("tok-1"));
    assert_eq!(synced.window, Some(window));
    assert_eq!(synced.last_success_at, Some(now()));

    // A network error keeps the cursor and backs off.
    let retry = now() + Duration::minutes(5);
    store
        .save_calendar_failed("primary", "offline", Some(retry), false, now())
        .await
        .unwrap();
    let failed = store.calendar_sync("primary").await.unwrap();
    assert_eq!(failed.sync_token.as_deref(), Some("tok-1"));
    assert_eq!(failed.failures, 1);
    assert!(failed.backing_off(now()));
    assert_eq!(failed.last_success_at, Some(now()), "last success kept");

    // 410 Gone drops the cursor so the next sync is a full one.
    store
        .save_calendar_failed("primary", "sync token expired", None, true, now())
        .await
        .unwrap();
    assert_eq!(
        store.calendar_sync("primary").await.unwrap().sync_token,
        None
    );

    // An incremental sync keeps the previous window.
    store
        .save_calendar_synced("primary", Some("tok-2"), None, now())
        .await
        .unwrap();
    let again = store.calendar_sync("primary").await.unwrap();
    assert_eq!(again.window, Some(window));
    assert_eq!(again.failures, 0);
    store.reset_calendar_sync().await.unwrap();
    assert_eq!(
        store.calendar_sync("primary").await.unwrap().sync_token,
        None
    );
}

mod apply {
    use super::*;
    use std::collections::HashSet;

    use sentri_core::calendar::{EventFields, Origin, SyncState};
    use sentri_core::calendar_sync::RemoteEvent;
    use sentri_storage::NewEntry;

    fn remote(id: &str, title: &str, etag: &str) -> RemoteEvent {
        RemoteEvent {
            calendar_id: "primary".into(),
            id: id.into(),
            cancelled: false,
            status: Some("confirmed".into()),
            fields: EventFields {
                title: title.into(),
                starts_at: now() + Duration::days(1),
                ends_at: Some(now() + Duration::days(1) + Duration::hours(1)),
                time_zone: Some("America/Lima".into()),
                ..EventFields::default()
            },
            etag: Some(etag.into()),
            updated: Some(now()),
            html_link: Some(format!("https://calendar.google.com/event?eid={id}")),
            recurring_event_id: None,
            editable: true,
        }
    }

    async fn entries(store: &Store) -> Vec<sentri_core::CalendarEntry> {
        store
            .entries_between(now() - Duration::days(10), now() + Duration::days(10))
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn imports_once_updates_and_removes() {
        let store = Store::in_memory().await.unwrap();
        let ev = remote("e1", "Standup", "1");
        let first = store
            .apply_remote_events(std::slice::from_ref(&ev), now())
            .await
            .unwrap();
        assert_eq!(first.inserted, 1);
        // The same page again (an interrupted sync repeated): no duplicate.
        let again = store.apply_remote_events(&[ev], now()).await.unwrap();
        assert_eq!(again.unchanged, 1);
        let list = entries(&store).await;
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].origin, Origin::Google);
        assert_eq!(list[0].sync_state, SyncState::Synced);
        assert_eq!(list[0].time_zone.as_deref(), Some("America/Lima"));

        let moved = remote("e1", "Standup (moved)", "2");
        assert_eq!(
            store
                .apply_remote_events(&[moved], now())
                .await
                .unwrap()
                .updated,
            1
        );
        assert_eq!(entries(&store).await[0].title, "Standup (moved)");

        let mut gone = remote("e1", "", "3");
        gone.cancelled = true;
        assert_eq!(
            store
                .apply_remote_events(&[gone], now())
                .await
                .unwrap()
                .removed,
            1
        );
        assert_eq!(entries(&store).await.len(), 0);
    }

    #[tokio::test]
    async fn local_changes_are_never_overwritten() {
        let store = Store::in_memory().await.unwrap();
        store
            .apply_remote_events(&[remote("e1", "Standup", "1")], now())
            .await
            .unwrap();
        let entry = entries(&store).await.remove(0);
        let edited = store
            .update_entry(
                entry.id,
                &NewEntry {
                    title: "Standup (my notes)".into(),
                    starts_at: entry.starts_at,
                    ends_at: entry.ends_at,
                    time_zone: entry.time_zone.clone(),
                    ..NewEntry::default()
                },
                now(),
            )
            .await
            .unwrap();
        assert_eq!(edited.sync_state, SyncState::Modified);

        let report = store
            .apply_remote_events(&[remote("e1", "Standup (Google)", "2")], now())
            .await
            .unwrap();
        assert_eq!(report.conflicts, 1);
        let after = entries(&store).await.remove(0);
        assert_eq!(after.title, "Standup (my notes)", "local version kept");
        assert_eq!(after.sync_state, SyncState::Conflict);

        // Deleted in Google while changed here: kept, marked.
        let mut gone = remote("e1", "", "3");
        gone.cancelled = true;
        let report = store.apply_remote_events(&[gone], now()).await.unwrap();
        assert_eq!(report.kept_deleted, 1);
        assert_eq!(
            entries(&store).await[0].sync_state,
            SyncState::RemoteDeleted
        );
    }

    #[tokio::test]
    async fn full_sync_sweeps_only_unlisted_entries_in_the_window() {
        let store = Store::in_memory().await.unwrap();
        store
            .apply_remote_events(
                &[remote("e1", "Kept", "1"), remote("e2", "Gone", "1")],
                now(),
            )
            .await
            .unwrap();
        let seen: HashSet<String> = ["e1".to_owned()].into();
        let outside = (now() + Duration::days(100), now() + Duration::days(200));
        let none = store
            .sweep_missing_events("primary", &seen, outside, now())
            .await
            .unwrap();
        assert_eq!(none.removed, 0, "outside the window: untouched");
        let window = (now() - Duration::days(30), now() + Duration::days(30));
        let swept = store
            .sweep_missing_events("primary", &seen, window, now())
            .await
            .unwrap();
        assert_eq!(swept.removed, 1);
        let titles: Vec<String> = entries(&store).await.into_iter().map(|e| e.title).collect();
        assert_eq!(titles, ["Kept"]);
    }
}

mod publish {
    use super::*;

    use sentri_core::calendar::{EventFields, Field, Origin, SyncState};
    use sentri_core::calendar_sync::RemoteEvent;
    use sentri_storage::NewEntry;

    fn local() -> NewEntry {
        NewEntry {
            title: "Rust meetup".into(),
            starts_at: now() + Duration::days(2),
            ends_at: Some(now() + Duration::days(2) + Duration::hours(2)),
            time_zone: Some("America/Lima".into()),
            ..NewEntry::default()
        }
    }

    fn stored(id: &str, fields: EventFields, etag: &str) -> RemoteEvent {
        RemoteEvent {
            calendar_id: "primary".into(),
            id: id.into(),
            cancelled: false,
            status: Some("confirmed".into()),
            fields,
            etag: Some(etag.into()),
            updated: Some(now()),
            html_link: Some("https://calendar.google.com/x".into()),
            recurring_event_id: None,
            editable: true,
        }
    }

    #[tokio::test]
    async fn publishing_reserves_one_id_and_marks_synced() {
        let store = Store::in_memory().await.unwrap();
        let entry = store.create_entry(&local(), now()).await.unwrap();
        let reserved = store
            .reserve_google_event(entry.id, "primary", "sentriabc")
            .await
            .unwrap();
        // A retry asks again with a new id: the first one is kept.
        let retried = store
            .reserve_google_event(entry.id, "primary", "sentrixyz")
            .await
            .unwrap();
        assert_eq!(retried.google, reserved.google);
        assert_eq!(retried.google.unwrap().event_id, "sentriabc");
        assert_eq!(retried.sync_state, SyncState::Local, "not confirmed yet");

        let published = store
            .mark_published(entry.id, &stored("sentriabc", entry.fields(), "1"), now())
            .await
            .unwrap();
        assert_eq!(published.sync_state, SyncState::Synced);
        assert_eq!(published.origin, Origin::Local, "created in SENTRI");
        assert!(published.in_google());
    }

    #[tokio::test]
    async fn deleting_a_published_entry_only_hides_it_here() {
        let store = Store::in_memory().await.unwrap();
        let entry = store.create_entry(&local(), now()).await.unwrap();
        store
            .reserve_google_event(entry.id, "primary", "sentriabc")
            .await
            .unwrap();
        store
            .mark_published(entry.id, &stored("sentriabc", entry.fields(), "1"), now())
            .await
            .unwrap();
        store.delete_entry(entry.id).await.unwrap();
        assert!(store.calendar_entry(entry.id).await.is_err(), "hidden");
        // Google still lists it: it does not come back.
        let report = store
            .apply_remote_events(&[stored("sentriabc", entry.fields(), "1")], now())
            .await
            .unwrap();
        assert_eq!(report.inserted, 0);
        assert!(store.calendar_entry(entry.id).await.is_err());

        // A purely local entry is deleted for real.
        let plain = store.create_entry(&local(), now()).await.unwrap();
        store.delete_entry(plain.id).await.unwrap();
        assert!(store.delete_entry(plain.id).await.is_err());
    }

    #[tokio::test]
    async fn conflicts_resolve_field_by_field_without_sending() {
        let store = Store::in_memory().await.unwrap();
        let entry = store.create_entry(&local(), now()).await.unwrap();
        store
            .reserve_google_event(entry.id, "primary", "sentriabc")
            .await
            .unwrap();
        store
            .mark_published(entry.id, &stored("sentriabc", entry.fields(), "1"), now())
            .await
            .unwrap();
        store
            .update_entry(
                entry.id,
                &NewEntry {
                    location: Some("Lima".into()),
                    ..local()
                },
                now(),
            )
            .await
            .unwrap();
        let mut remote = entry.fields();
        remote.title = "Rust meetup (room 2)".into();
        store
            .apply_remote_events(&[stored("sentriabc", remote.clone(), "2")], now())
            .await
            .unwrap();
        let conflict = store.entry_conflict(entry.id).await.unwrap().unwrap();
        let mine = store.calendar_entry(entry.id).await.unwrap();
        assert_eq!(mine.sync_state, SyncState::Conflict);
        assert_eq!(
            mine.fields().changed(&conflict.remote),
            [Field::Title, Field::Location]
        );

        // Keep my location, take Google's title.
        let chosen = mine.fields().take(&conflict.remote, &[Field::Title]);
        let resolved = store
            .resolve_conflict(entry.id, &chosen, now())
            .await
            .unwrap();
        assert_eq!(resolved.title, "Rust meetup (room 2)");
        assert_eq!(resolved.location.as_deref(), Some("Lima"));
        assert_eq!(
            resolved.sync_state,
            SyncState::Modified,
            "waits for a publish"
        );
        assert_eq!(resolved.google.unwrap().etag.as_deref(), Some("2"));
        assert!(store.entry_conflict(entry.id).await.unwrap().is_none());
        assert_eq!(store.pending_entries().await.unwrap().len(), 1);

        let kept = store.unlink_entry(entry.id, now()).await.unwrap();
        assert_eq!(kept.sync_state, SyncState::Local);
        assert!(kept.google.is_none());
    }
}
