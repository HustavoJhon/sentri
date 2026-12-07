mod common;

use chrono::Duration;
use common::{now, opp};
use sentri_core::{Action, Category, Flag};
use sentri_storage::{RunStatus, Store};

#[tokio::test]
async fn records_latest_run_per_source() {
    let store = Store::in_memory().await.unwrap();
    let first = store.start_run("rss", now()).await.unwrap();
    store
        .finish_run(first, now(), Err("timeout"))
        .await
        .unwrap();
    let second = store.start_run("rss", now()).await.unwrap();
    store.finish_run(second, now(), Ok((10, 3))).await.unwrap();
    let gh = store.start_run("github", now()).await.unwrap();

    let runs = store.latest_runs().await.unwrap();
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[0].source_name, "github");
    assert_eq!(runs[0].status, RunStatus::Running);
    assert_eq!(runs[0].id, gh);
    assert_eq!(runs[1].status, RunStatus::Succeeded);
    assert_eq!((runs[1].items_seen, runs[1].items_new), (10, 3));
}

#[tokio::test]
async fn computes_dashboard_stats() {
    let store = Store::in_memory().await.unwrap();
    let mut a = opp("https://a.example/", "A", Category::Hackathon);
    a.dates.deadline = Some(now() + Duration::days(2));
    let id = store.upsert_opportunity(&a).await.unwrap().id();
    store
        .upsert_opportunity(&opp("https://b.example/", "B", Category::Job))
        .await
        .unwrap();
    store
        .apply_action(id, Action::Set(Flag::Saved), now())
        .await
        .unwrap();

    let stats = store.stats(now() - Duration::days(1), now()).await.unwrap();
    assert_eq!(stats.total, 2);
    assert_eq!(stats.new_since, 2);
    assert_eq!(stats.saved, 1);
    assert_eq!(stats.upcoming_deadlines, 1);
}

#[tokio::test]
async fn recovers_interrupted_runs() {
    let store = Store::in_memory().await.unwrap();
    store.start_run("rss", now()).await.unwrap();
    assert_eq!(store.fail_interrupted_runs(now()).await.unwrap(), 1);
    let run = &store.latest_runs().await.unwrap()[0];
    assert_eq!(run.status, RunStatus::Failed);
    assert_eq!(run.error.as_deref(), Some("interrupted"));
    assert_eq!(store.fail_interrupted_runs(now()).await.unwrap(), 0);
}

#[tokio::test]
async fn tracks_source_health_with_backoff() {
    let store = Store::in_memory().await.unwrap();
    let fresh = store.source_state("rss").await.unwrap();
    assert_eq!(fresh.consecutive_failures, 0);
    assert!(!fresh.backing_off(now()));

    store
        .record_source_success("rss", Some("\"v1\""), None, now())
        .await
        .unwrap();
    let failed = store
        .record_source_failure("rss", "timeout", now())
        .await
        .unwrap();
    assert_eq!(failed.consecutive_failures, 1);
    assert!(failed.backing_off(now()));
    assert!(!failed.backing_off(now() + Duration::minutes(16)));
    assert_eq!(
        failed.etag.as_deref(),
        Some("\"v1\""),
        "validators survive failures"
    );
    let again = store
        .record_source_failure("rss", "timeout", now())
        .await
        .unwrap();
    assert_eq!(again.next_attempt_at, Some(now() + Duration::minutes(30)));

    store
        .record_source_success("rss", None, None, now())
        .await
        .unwrap();
    let ok = store.source_state("rss").await.unwrap();
    assert_eq!(ok.consecutive_failures, 0);
    assert_eq!(
        ok.etag.as_deref(),
        Some("\"v1\""),
        "kept when the server sends none"
    );
    assert_eq!(
        ok.last_error.as_deref(),
        Some("timeout"),
        "last error remains visible"
    );
    store
        .record_source_failure("atom", "dns", now())
        .await
        .unwrap();
    let all = store.source_states().await.unwrap();
    assert_eq!(
        all.iter()
            .map(|s| s.source_name.as_str())
            .collect::<Vec<_>>(),
        ["atom", "rss"]
    );
    for state in &all {
        assert_eq!(
            *state,
            store.source_state(&state.source_name).await.unwrap()
        );
    }
}
