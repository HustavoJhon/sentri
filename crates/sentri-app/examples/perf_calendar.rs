//! Times the calendar with Google Calendar events on synthetic data: no
//! network, no account.
//!
//! ```text
//! cargo run --release -p sentri-app --example perf_calendar -- [events]
//! ```
//!
//! Imports `events` Google events (default 2000, over two years) into a
//! temporary database, as a first sync would, then times an incremental
//! sync of 50 changes, opening a month and the agenda (what the TUI loads),
//! and the pending list behind the status line.

use std::path::Path;
use std::time::Instant;

use chrono::{DateTime, Duration, Utc};
use sentri_app::{Config, Sentri};
use sentri_core::calendar::EventFields;
use sentri_core::calendar_sync::RemoteEvent;
use sentri_storage::Store;

fn event(i: usize, start: DateTime<Utc>, version: u32) -> RemoteEvent {
    let n = i64::try_from(i).unwrap_or(0);
    let starts_at = start + Duration::hours(n * 9);
    RemoteEvent {
        calendar_id: "primary".into(),
        id: format!("event{i:06}"),
        cancelled: false,
        status: Some("confirmed".into()),
        fields: EventFields {
            title: format!("Meeting {i} v{version}"),
            description: Some("Agenda\n\n- one\n- two".into()),
            location: Some("Lima".into()),
            starts_at,
            ends_at: Some(starts_at + Duration::hours(1)),
            all_day: false,
            time_zone: Some("America/Lima".into()),
        },
        etag: Some(format!("\"{version}-{i}\"")),
        updated: Some(Utc::now()),
        html_link: Some(format!("https://www.google.com/calendar/event?eid={i}")),
        recurring_event_id: None,
        editable: true,
    }
}

async fn time<T, F: Future<Output = T>>(label: &str, f: F) -> T {
    let started = Instant::now();
    let out = f.await;
    println!("{label:<44} {:>9.2?}", started.elapsed());
    out
}

#[tokio::main]
async fn main() {
    let events: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(2000);
    let dir = tempfile::tempdir().expect("temporary directory");
    let mut config = Config::parse("", Path::new("perf")).expect("config");
    config.storage.database = Some(dir.path().join("perf.db"));
    let store = Store::open(&dir.path().join("perf.db"))
        .await
        .expect("database");
    let app = Sentri::with_store(config, store.clone(), true).expect("app");
    let now = Utc::now();
    let start = now - Duration::days(365);
    let all: Vec<RemoteEvent> = (0..events).map(|i| event(i, start, 1)).collect();

    println!("{events} Google events");
    time(
        "First sync: apply every event",
        store.apply_remote_events(&all, now),
    )
    .await
    .expect("apply");
    let changes: Vec<RemoteEvent> = (0..50).map(|i| event(i * 7, start, 2)).collect();
    let applied = time(
        "Incremental sync: apply 50 changes",
        store.apply_remote_events(&changes, now),
    )
    .await
    .expect("apply");
    assert_eq!(applied.updated, 50);
    time(
        "Same page again (unchanged etags)",
        store.apply_remote_events(&changes, now),
    )
    .await
    .expect("apply");
    let month = time(
        "Open a month (calendar + suggestions)",
        app.calendar(now - Duration::days(7), now + Duration::days(35)),
    )
    .await
    .expect("calendar");
    println!("  {} entries in the month view", month.entries.len());
    time(
        "Open the agenda (one year ahead)",
        app.calendar(now, now + Duration::days(365)),
    )
    .await
    .expect("calendar");
    time(
        "Pending entries (status line)",
        app.pending_calendar_entries(),
    )
    .await
    .expect("pending");
}
