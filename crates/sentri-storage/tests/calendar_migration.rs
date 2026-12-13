//! Migration 0011 (Google Calendar) on a database from phase 3.

use sentri_storage::Store;
use sqlx::Row;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

#[tokio::test]
async fn migration_from_phase_three_keeps_entries_as_local() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sentri.db");
    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options.clone())
        .await
        .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations = before
        .migrations
        .iter()
        .filter(|m| m.version < 11)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO calendar_entries (kind, title, starts_at, all_day, created_at, updated_at)
         VALUES ('personal', 'Study', 1000, 0, 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.unwrap();
    let entries = store
        .entries_between(
            chrono::DateTime::from_timestamp(0, 0).unwrap(),
            chrono::DateTime::from_timestamp(5000, 0).unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(entries.len(), 1, "kept");
    drop(store);

    let pool = SqlitePoolOptions::new()
        .connect_with(options)
        .await
        .unwrap();
    let row = sqlx::query("SELECT origin, sync_state, hidden, date_source FROM calendar_entries")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(row.get::<String, _>("origin"), "local");
    assert_eq!(row.get::<String, _>("sync_state"), "local");
    assert!(!row.get::<bool, _>("hidden"));
    assert_eq!(row.get::<Option<String>, _>("date_source"), None);
    for table in ["google_calendars", "calendar_conflicts", "app_meta"] {
        let n: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?",
        )
        .bind(table)
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(n, 1, "{table} created");
    }
    // No column of the new schema is meant for credentials.
    let columns: Vec<String> =
        sqlx::query_scalar("SELECT name FROM pragma_table_info('google_calendars')")
            .fetch_all(&pool)
            .await
            .unwrap();
    assert!(
        !columns
            .iter()
            .any(|c| c.contains("access") || c.contains("refresh"))
    );
}
