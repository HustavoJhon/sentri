mod common;

use chrono::Duration;
use common::{now, opp};
use sentri_core::{Action, Category, EntryKind};
use sentri_storage::{NewEntry, StorageError, Store};

#[tokio::test]
async fn scheduling_creates_one_entry_per_date_kind() {
    let store = Store::in_memory().await.unwrap();
    let mut o = opp("https://event.example/", "DevFest", Category::Conference);
    o.dates.starts_at = Some(now() + Duration::days(10));
    o.dates.deadline = Some(now() + Duration::days(3));
    let id = store.upsert_opportunity(&o).await.unwrap().id();

    let entries = store.schedule_opportunity(id, now()).await.unwrap();
    let kinds: Vec<EntryKind> = entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [EntryKind::Deadline, EntryKind::Event]);
    // Again: no duplicates, and history logs it once.
    assert_eq!(
        store.schedule_opportunity(id, now()).await.unwrap().len(),
        2
    );
    let scheduled = store
        .history(10)
        .await
        .unwrap()
        .iter()
        .filter(|h| h.action == Action::Scheduled)
        .count();
    assert_eq!(scheduled, 1);

    let undated = store
        .upsert_opportunity(&opp("https://x.example/", "X", Category::Other))
        .await
        .unwrap()
        .id();
    assert!(matches!(
        store.schedule_opportunity(undated, now()).await,
        Err(StorageError::Invalid(_))
    ));
}

#[tokio::test]
async fn personal_entries_crud_and_range_queries() {
    let store = Store::in_memory().await.unwrap();
    let new = NewEntry {
        kind: EntryKind::Personal,
        title: "Study Rust".into(),
        starts_at: now(),
        ends_at: Some(now() + Duration::hours(2)),
        all_day: false,
        notes: Some("Chapter 8".into()),
        location: Some("  Home  ".into()),
        time_zone: Some("America/Lima".into()),
    };
    let entry = store.create_entry(&new, now()).await.unwrap();
    let edited = store
        .update_entry(
            entry.id,
            &NewEntry {
                title: "Study Rust ch. 8".into(),
                ..new.clone()
            },
            now(),
        )
        .await
        .unwrap();
    assert_eq!(edited.title, "Study Rust ch. 8");
    assert_eq!(edited.location.as_deref(), Some("Home"), "cleaned");
    assert_eq!(edited.time_zone.as_deref(), Some("America/Lima"));
    assert_eq!(edited.sync_state, sentri_core::calendar::SyncState::Local);
    assert!(edited.google.is_none());
    let bad_zone = NewEntry {
        time_zone: Some("Nowhere/Here".into()),
        ..new.clone()
    };
    assert!(store.create_entry(&bad_zone, now()).await.is_err());
    let bad = NewEntry {
        ends_at: Some(now() - Duration::hours(1)),
        ..new.clone()
    };
    assert!(store.create_entry(&bad, now()).await.is_err());

    let range = store
        .entries_between(now() - Duration::days(1), now() + Duration::days(1))
        .await
        .unwrap();
    assert_eq!(range.len(), 1);
    store.delete_entry(entry.id).await.unwrap();
    assert!(store.delete_entry(entry.id).await.is_err());

    let mut dated = opp("https://d.example/", "Deadline", Category::Scholarship);
    dated.dates.deadline = Some(now() + Duration::hours(5));
    store.upsert_opportunity(&dated).await.unwrap();
    let found = store
        .dated_between(now(), now() + Duration::days(1))
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
}

#[tokio::test]
async fn reviewed_opportunity_events_are_saved_once_with_their_date_source() {
    use sentri_core::calendar::DateSource;
    let store = Store::in_memory().await.unwrap();
    let id = store
        .upsert_opportunity(&opp("https://h.example/", "Hackathon", Category::Hackathon))
        .await
        .unwrap()
        .id();
    let typed = NewEntry {
        kind: EntryKind::Event,
        title: "Hackathon".into(),
        starts_at: now() + Duration::days(9),
        location: Some("Online".into()),
        ..NewEntry::default()
    };
    let first = store
        .save_opportunity_entry(id, &typed, DateSource::User, now())
        .await
        .unwrap();
    assert_eq!(first.date_source, Some(DateSource::User));
    assert_eq!(first.opportunity_id, Some(id.0));
    let again = store
        .save_opportunity_entry(
            id,
            &NewEntry {
                title: "Hackathon (day 1)".into(),
                ..typed
            },
            DateSource::User,
            now(),
        )
        .await
        .unwrap();
    assert_eq!(again.id, first.id, "no duplicate");
    assert_eq!(again.title, "Hackathon (day 1)");
    let scheduled = store
        .history(10)
        .await
        .unwrap()
        .iter()
        .filter(|h| h.action == Action::Scheduled)
        .count();
    assert_eq!(scheduled, 1);
}
