//! Exclusions and the stored technology profile (migration 0012).

use chrono::{DateTime, Utc};
use sentri_core::github::{TechProfile, Tier};
use sentri_storage::{ExclusionKind, Store};
use sqlx::Row;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(secs, 0).unwrap()
}

#[tokio::test]
async fn exclusions_are_per_account_lowercase_and_reversible() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("s.db")).await.unwrap();
    let set = |kind, key: &'static str, on| {
        let store = store.clone();
        async move {
            store
                .set_github_exclusion("Me", kind, key, on, at(1))
                .await
                .unwrap()
        }
    };
    assert!(set(ExclusionKind::Repo, "Me/Dotfiles", true).await);
    assert!(
        !set(ExclusionKind::Repo, "me/dotfiles", true).await,
        "already"
    );
    assert!(set(ExclusionKind::Tech, "Docker", true).await);
    let ex = store.github_exclusions("me").await.unwrap();
    assert!(ex.excludes_repo("me/dotfiles"));
    assert!(ex.excludes_tech("docker"));
    assert!(store.github_exclusions("other").await.unwrap().is_empty());
    assert!(set(ExclusionKind::Tech, "docker", false).await);
    assert!(
        store
            .github_exclusions("me")
            .await
            .unwrap()
            .techs
            .is_empty()
    );
}

#[tokio::test]
async fn the_profile_is_stored_as_one_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("s.db")).await.unwrap();
    assert_eq!(store.match_profile("me").await.unwrap(), None);
    let profile = TechProfile {
        techs: vec![sentri_core::github::ProfileTech {
            id: "rust".into(),
            name: "Rust".into(),
            kind: None,
            tier: Tier::Predominant,
            active: true,
            repos: 3,
            projects: vec!["sentri".into()],
            terms: vec!["rust".into()],
        }],
        repos: 3,
        built_at: Some(at(5)),
    };
    store
        .save_match_profile("Me", &profile, at(5))
        .await
        .unwrap();
    store
        .save_match_profile("me", &profile, at(6))
        .await
        .unwrap();
    assert_eq!(store.match_profile("ME").await.unwrap(), Some(profile));
}

#[tokio::test]
async fn migration_from_phase_four_keeps_github_data() {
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
        .filter(|m| m.version < 12)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.unwrap();
    let repo = serde_json::to_string(&sentri_core::github::Repo {
        id: 7,
        full_name: "me/sentri".into(),
        name: "sentri".into(),
        html_url: "https://github.com/me/sentri".into(),
        ..sentri_core::github::Repo::default()
    })
    .unwrap();
    sqlx::query(
        "INSERT INTO github_repos (id, account, full_name, repo, listed_at)
         VALUES (7, 'me', 'me/sentri', ?, 1)",
    )
    .bind(repo)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO github_tracking (repo_id, full_name, state, updated_at) VALUES (99, 'rust-lang/rust', 'following', 1)")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.unwrap();
    let projects = store.github_projects("me").await.unwrap();
    assert_eq!(projects.len(), 1, "kept");
    assert_eq!(projects[0].repo.full_name, "me/sentri");
    assert!(store.github_exclusions("me").await.unwrap().is_empty());
    drop(store);

    let pool = SqlitePoolOptions::new()
        .connect_with(options)
        .await
        .unwrap();
    let row = sqlx::query("SELECT state FROM github_tracking")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(row.get::<String, _>("state"), "following");
}
