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
