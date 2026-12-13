//! GitHub "My Projects" persistence (migration 0009).

use chrono::{DateTime, Duration, Utc};
use sentri_core::github::{Analysis, Repo};
use sentri_storage::{HttpValidators, Store};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
        .unwrap()
        .to_utc()
}

fn repo(id: i64, name: &str, stars: u64) -> Repo {
    Repo {
        id,
        full_name: format!("Me/{name}"),
        name: name.into(),
        html_url: format!("https://github.com/Me/{name}"),
        default_branch: "main".into(),
        pushed_at: Some(now() - Duration::days(id)),
        stars,
        ..Repo::default()
    }
}

#[tokio::test]
async fn listing_keeps_analysis_records_snapshots_and_never_deletes() {
    let store = Store::in_memory().await.unwrap();
    assert_eq!(store.github_projects("me").await.unwrap(), vec![]);
    store
        .save_github_repos(
            "Me",
            &[repo(1, "a", 1), repo(2, "b", 0)],
            now() - Duration::days(10),
        )
        .await
        .unwrap();
    let analysis = Analysis {
        analyzed_at: Some(now()),
        languages: vec![("Rust".into(), 100)],
        open_pulls: Some(2),
        ..Analysis::default()
    };
    store
        .save_github_analysis(1, &analysis, now())
        .await
        .unwrap();

    // A later listing: `a` gained stars, `b` is gone.
    store
        .save_github_repos("me", &[repo(1, "a", 5)], now())
        .await
        .unwrap();
    assert_eq!(
        store
            .mark_missing_github_repos("ME", &[1], now())
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .mark_missing_github_repos("me", &[1], now())
            .await
            .unwrap(),
        0,
        "already marked"
    );

    let projects = store.github_projects("me").await.unwrap();
    assert_eq!(projects.len(), 2, "nothing is deleted");
    let a = &projects[0];
    assert_eq!(a.repo.stars, 5);
    assert_eq!(
        a.analysis.as_ref(),
        Some(&analysis),
        "relisting keeps the analysis"
    );
    assert_eq!(a.missing_since, None);
    let counts: Vec<u64> = a.snapshots.iter().map(|s| s.stars).collect();
    assert_eq!(counts, [1, 5], "one snapshot per day, oldest first");
    let b = &projects[1];
    assert_eq!(b.missing_since, Some(now()));

    // Listed again: no longer missing.
    store
        .save_github_repos("me", &[repo(2, "b", 0)], now())
        .await
        .unwrap();
    let projects = store.github_projects("me").await.unwrap();
    assert!(projects.iter().all(|p| p.missing_since.is_none()));
    // Another account sees nothing of this one.
    assert_eq!(store.github_projects("someone").await.unwrap(), vec![]);
}

#[tokio::test]
async fn same_day_snapshots_are_replaced_and_old_ones_pruned() {
    let store = Store::in_memory().await.unwrap();
    let long_ago = now() - Duration::days(sentri_storage::SNAPSHOT_RETENTION_DAYS + 5);
    store
        .save_github_repos("me", &[repo(1, "a", 1)], long_ago)
        .await
        .unwrap();
    store
        .save_github_repos("me", &[repo(1, "a", 2)], now())
        .await
        .unwrap();
    store
        .save_github_repos("me", &[repo(1, "a", 3)], now())
        .await
        .unwrap();
    let projects = store.github_projects("me").await.unwrap();
    let days: Vec<(String, u64)> = projects[0]
        .snapshots
        .iter()
        .map(|s| (s.day.to_string(), s.stars))
        .collect();
    assert_eq!(days, [("2026-12-12".to_owned(), 3)]);
}

#[tokio::test]
async fn reads_can_skip_old_snapshots() {
    let store = Store::in_memory().await.unwrap();
    for days_ago in [40, 20, 0] {
        store
            .save_github_repos("me", &[repo(1, "a", 1)], now() - Duration::days(days_ago))
            .await
            .unwrap();
    }
    assert_eq!(
        store.github_projects("me").await.unwrap()[0]
            .snapshots
            .len(),
        3
    );
    let since = (now() - Duration::days(30)).date_naive();
    let recent = store.github_projects_since("me", since).await.unwrap();
    let days: Vec<String> = recent[0]
        .snapshots
        .iter()
        .map(|s| s.day.to_string())
        .collect();
    assert_eq!(
        days,
        ["2026-11-22", "2026-12-12"],
        "older rows stay stored, unread"
    );
}

#[tokio::test]
async fn sync_state_backs_off_and_honors_retry_times() {
    let store = Store::in_memory().await.unwrap();
    let fresh = store.github_sync("Me").await.unwrap();
    assert_eq!(fresh.account, "me");
    assert!(!fresh.backing_off(now()));

    let after_one = store
        .record_github_failure("me", "HTTP 500", None, now())
        .await
        .unwrap();
    assert_eq!(after_one.consecutive_failures, 1);
    assert_eq!(
        after_one.next_attempt_at,
        Some(now() + Duration::minutes(15))
    );
    assert!(after_one.backing_off(now()));

    let reset = now() + Duration::minutes(42);
    let limited = store
        .record_github_failure("me", "rate limited", Some(reset), now())
        .await
        .unwrap();
    assert_eq!(
        limited.next_attempt_at,
        Some(reset),
        "GitHub's reset time wins"
    );

    let mut ok = limited.clone();
    ok.consecutive_failures = 0;
    ok.next_attempt_at = None;
    ok.listed_at = Some(now());
    ok.rate_remaining = Some(4999);
    store.save_github_sync(&ok).await.unwrap();
    assert_eq!(store.github_sync("me").await.unwrap(), ok);
}

#[tokio::test]
async fn validators_are_stored_per_url() {
    let store = Store::in_memory().await.unwrap();
    let url = "https://api.github.com/users/me/repos?page=1";
    assert_eq!(
        store.github_validators(url).await.unwrap(),
        HttpValidators::default()
    );
    let v = HttpValidators {
        etag: Some("W/\"abc\"".into()),
        last_modified: None,
    };
    store.save_github_validators(url, &v, now()).await.unwrap();
    assert_eq!(store.github_validators(url).await.unwrap(), v);
}

#[tokio::test]
async fn migration_adds_the_tables_to_an_existing_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sentri.db");
    // The database as phase 1 left it: migrations 1–8.
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations = before
        .migrations
        .iter()
        .filter(|m| m.version < 9)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.unwrap();
    sqlx::query("INSERT INTO source_state (source_name, consecutive_failures) VALUES ('feed', 2)")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.unwrap();
    assert_eq!(
        store
            .source_state("feed")
            .await
            .unwrap()
            .consecutive_failures,
        2,
        "existing data is untouched"
    );
    store
        .save_github_repos("me", &[repo(1, "a", 1)], now())
        .await
        .unwrap();
    assert_eq!(store.github_projects("me").await.unwrap().len(), 1);
    drop(store);
    // Reopening applies nothing twice.
    let again = Store::open(&path).await.unwrap();
    assert_eq!(again.github_projects("me").await.unwrap().len(), 1);
}
