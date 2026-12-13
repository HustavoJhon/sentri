//! GitHub "Open Source" and "Contributions" persistence (migration 0010):
//! stars, activity, personal tracking, cached issues and marks, and
//! per-resource sync state.

use chrono::{DateTime, Duration, Utc};
use sentri_core::github::{Issue, Mark, Release, Repo, RepoActivity, Track};
use sentri_storage::{Store, resource};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
        .unwrap()
        .to_utc()
}

fn repo(id: i64, name: &str) -> Repo {
    Repo {
        id,
        full_name: name.into(),
        name: name.rsplit('/').next().unwrap().into(),
        html_url: format!("https://github.com/{name}"),
        pushed_at: Some(now() - Duration::days(id)),
        ..Repo::default()
    }
}

fn issue(id: i64, repo: &str) -> Issue {
    Issue {
        id,
        number: id.unsigned_abs(),
        repo: repo.into(),
        title: format!("Issue {id}"),
        url: format!("https://github.com/{repo}/issues/{id}"),
        labels: vec!["good first issue".into()],
        open: true,
        updated_at: Some(now()),
        ..Issue::default()
    }
}

#[tokio::test]
async fn stars_keep_activity_and_unstarring_hides_untracked_projects() {
    let store = Store::in_memory().await.unwrap();
    let starred = now() - Duration::days(30);
    store
        .save_github_stars(
            "Me",
            &[
                (repo(1, "tokio-rs/axum"), Some(starred)),
                (repo(2, "a/b"), None),
            ],
            now(),
        )
        .await
        .unwrap();
    let activity = RepoActivity {
        checked_at: Some(now()),
        releases: vec![Release {
            tag: "v1".into(),
            name: None,
            published_at: Some(now()),
            prerelease: false,
            url: None,
            summary: Some("notes".into()),
        }],
        ..RepoActivity::default()
    };
    store.save_oss_activity(1, &activity, now()).await.unwrap();
    // Listed again: metadata refreshed, activity kept.
    let mut renamed = repo(1, "tokio-rs/axum");
    renamed.stars = 9;
    store
        .save_github_stars("me", &[(renamed, None), (repo(2, "a/b"), None)], now())
        .await
        .unwrap();
    let repos = store.oss_repos("me").await.unwrap();
    assert_eq!(repos.len(), 2);
    let axum = repos.iter().find(|r| r.repo.id == 1).unwrap();
    assert_eq!(axum.repo.stars, 9);
    assert_eq!(axum.starred_at, Some(starred), "first star date kept");
    assert_eq!(axum.activity.as_ref().unwrap().releases[0].tag, "v1");
    assert!(axum.starred);

    // b/2 is followed, then both stars are removed on GitHub.
    store
        .set_github_tracking(&repo(2, "a/b"), Some(Track::Following), now())
        .await
        .unwrap();
    assert_eq!(store.mark_unstarred("me", &[], now()).await.unwrap(), 2);
    let repos = store.oss_repos("me").await.unwrap();
    assert_eq!(repos.len(), 1, "only the followed project stays");
    assert!(!repos[0].starred);
    assert_eq!(repos[0].unstarred_since, Some(now()));
    assert!(repos[0].following());
    assert_eq!(
        store.oss_repos("someone").await.unwrap().len(),
        1,
        "tracking is personal"
    );
}

#[tokio::test]
async fn tracking_and_notes_are_independent_and_cleared_rows_vanish() {
    let store = Store::in_memory().await.unwrap();
    let r = repo(5, "serde-rs/serde");
    store.save_oss_repo(&r, now()).await.unwrap();
    store
        .set_github_repo_note(&r, Some("  read the derive docs \u{1b}[31m "), now())
        .await
        .unwrap();
    store
        .set_github_tracking(&r, Some(Track::Ignored), now())
        .await
        .unwrap();
    let repos = store.oss_repos("me").await.unwrap();
    assert_eq!(repos[0].tracking.track, Some(Track::Ignored));
    assert_eq!(
        repos[0].tracking.note.as_deref(),
        Some("read the derive docs [31m"),
        "notes are cleaned text"
    );
    store.set_github_tracking(&r, None, now()).await.unwrap();
    assert!(
        store.oss_repos("me").await.unwrap()[0]
            .tracking
            .note
            .is_some()
    );
    store
        .set_github_repo_note(&r, Some("  "), now())
        .await
        .unwrap();
    assert!(
        store.oss_repos("me").await.unwrap().is_empty(),
        "nothing left to show"
    );
    assert_eq!(
        store
            .oss_repos_named(&["SERDE-RS/serde".into()])
            .await
            .unwrap()
            .len(),
        1,
        "metadata stays cached"
    );
}

#[tokio::test]
async fn issues_are_cached_marked_refreshed_and_pruned_safely() {
    let store = Store::in_memory().await.unwrap();
    store
        .save_oss_repo(&repo(1, "tokio-rs/axum"), now())
        .await
        .unwrap();
    let old = now() - Duration::days(40);
    store
        .save_github_issues(
            &[
                (issue(10, "tokio-rs/axum"), Some("Rust".into())),
                (issue(11, "a/b"), None),
                (issue(12, "a/b"), None),
            ],
            old,
        )
        .await
        .unwrap();
    // A later search sees 10 again, without a language.
    store
        .save_github_issues(&[(issue(10, "Tokio-rs/Axum"), None)], now())
        .await
        .unwrap();
    store
        .set_github_issue_mark(11, Some(Mark::Saved), now())
        .await
        .unwrap();
    store
        .set_github_issue_note(12, Some("ask first"), now())
        .await
        .unwrap();
    let recent = store
        .github_contributions(now() - Duration::days(7))
        .await
        .unwrap();
    let ids: Vec<i64> = recent.iter().map(|c| c.issue.id).collect();
    assert_eq!(ids.len(), 3, "seen recently, or marked: {ids:?}");
    let axum = recent.iter().find(|c| c.issue.id == 10).unwrap();
    assert_eq!(axum.language.as_deref(), Some("Rust"), "language kept");
    assert_eq!(axum.repo.as_ref().unwrap().id, 1, "metadata joined by name");
    assert_eq!(axum.first_seen_at, Some(old));
    let saved = recent.iter().find(|c| c.issue.id == 11).unwrap();
    assert!(saved.saved());

    // Closed on GitHub: content updated, last sighting kept.
    let mut closed = issue(11, "a/b");
    closed.open = false;
    store.update_github_issue(&closed, now()).await.unwrap();
    // Pruning removes unmarked issues only.
    store.set_github_issue_note(12, None, now()).await.unwrap();
    assert_eq!(
        store
            .prune_github_issues(now() - Duration::days(30))
            .await
            .unwrap(),
        1
    );
    let left = store.github_contributions(old).await.unwrap();
    let ids: Vec<i64> = left.iter().map(|c| c.issue.id).collect();
    assert!(ids.contains(&10) && ids.contains(&11) && !ids.contains(&12));
    assert!(!left.iter().find(|c| c.issue.id == 11).unwrap().issue.open);
}

#[tokio::test]
async fn resource_sync_backs_off_and_tracks_its_own_quota() {
    let store = Store::in_memory().await.unwrap();
    let fresh = store.github_resource("Me", resource::ISSUES).await.unwrap();
    assert_eq!(fresh.consecutive_failures, 0);
    let reset = now() + Duration::seconds(40);
    let failed = store
        .record_github_resource_failure("me", resource::ISSUES, "rate limited", Some(reset), now())
        .await
        .unwrap();
    assert!(failed.backing_off(now()));
    assert_eq!(failed.next_attempt_at, Some(reset));
    let mut quota = failed.clone();
    quota.rate_remaining = Some(0);
    quota.rate_reset_at = Some(reset);
    store.save_github_resource(&quota).await.unwrap();
    let read = store.github_resource("ME", resource::ISSUES).await.unwrap();
    assert_eq!(read.exhausted_until(now()), Some(reset));
    assert_eq!(read.exhausted_until(reset + Duration::seconds(1)), None);
    // Other resources are independent.
    assert!(
        !store
            .github_resource("me", resource::STARS)
            .await
            .unwrap()
            .backing_off(now())
    );
}

#[tokio::test]
async fn migration_from_phase_two_keeps_my_projects() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sentri.db");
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
        .filter(|m| m.version < 10)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO github_repos (id, account, full_name, repo, listed_at)
         VALUES (1, 'me', 'me/a', '{\"id\":1,\"name\":\"a\",\"full_name\":\"me/a\",\
          \"description\":null,\"html_url\":\"https://github.com/me/a\",\"language\":null,\
          \"topics\":[],\"fork\":false,\"archived\":false,\"private\":false,\
          \"default_branch\":\"main\",\"license\":null,\"created_at\":null,\
          \"updated_at\":null,\"pushed_at\":null,\"stars\":0,\"forks\":0,\"open_issues\":0}', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO github_sync (account, rate_remaining) VALUES ('me', 42)")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.github_projects("me").await.unwrap().len(), 1, "kept");
    assert_eq!(
        store.github_sync("me").await.unwrap().rate_remaining,
        Some(42)
    );
    store
        .save_github_stars("me", &[(repo(9, "x/y"), None)], now())
        .await
        .unwrap();
    assert_eq!(store.oss_repos("me").await.unwrap().len(), 1);
    drop(store);
    let again = Store::open(&path).await.unwrap();
    assert_eq!(again.oss_repos("me").await.unwrap().len(), 1);
}
