//! The FTS5 search index (migration 0008) follows every write.

mod common;

use common::opp;
use sentri_core::Category;
use sentri_storage::Store;
use sqlx::Row;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

const NONE: [i64; 0] = [];

/// Ids of the items whose index row matches an FTS5 expression.
async fn matching(pool: &sqlx::SqlitePool, expr: &str) -> Vec<i64> {
    sqlx::query(
        "SELECT rowid FROM opportunity_search WHERE opportunity_search MATCH ? ORDER BY rowid",
    )
    .bind(expr)
    .fetch_all(pool)
    .await
    .unwrap()
    .iter()
    .map(|r| r.get(0))
    .collect()
}

async fn file_pool(path: &std::path::Path) -> sqlx::SqlitePool {
    SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(path)
                .create_if_missing(true)
                .foreign_keys(true),
        )
        .await
        .unwrap()
}

#[tokio::test]
async fn migration_indexes_items_stored_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sentri.db");
    // A database as the previous release left it: migrations 1–7 only.
    let pool = file_pool(&path).await;
    let mut before = sqlx::migrate!("./migrations");
    before.migrations = before
        .migrations
        .iter()
        .filter(|m| m.version < 8)
        .cloned()
        .collect::<Vec<_>>()
        .into();
    before.run(&pool).await.unwrap();
    sqlx::query(
        "INSERT INTO opportunities (fingerprint, canonical_url, original_url, source_kind,
             source_name, title, summary, category, modality, cost_kind, eligibility,
             discovered_at, updated_at, location)
         VALUES ('f1', 'https://a.example/', 'https://a.example/', 'rss', 'feed',
                 'Hackathon de Rust', 'Construye en equipo', 'hackathon', 'in_person',
                 'unknown', 'unknown', 0, 0, 'Cusco, Perú')",
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO opportunity_tags (opportunity_id, tag) VALUES (1, 'webassembly')")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.unwrap();
    store.close().await;
    let pool = file_pool(&path).await;
    assert_eq!(matching(&pool, "rust").await, vec![1]);
    assert_eq!(matching(&pool, "peru").await, vec![1], "accents ignored");
    assert_eq!(matching(&pool, "tags : webassembly").await, vec![1]);
    assert_eq!(matching(&pool, "category : hackathon").await, vec![1]);
}

#[tokio::test]
async fn index_follows_inserts_edits_tags_and_deletes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sentri.db");
    let store = Store::open(&path).await.unwrap();
    let mut o = opp("https://jobs.example/1", "Backend engineer", Category::Job);
    o.author.name = Some("Acme Corp".into());
    o.tags = vec!["c++".into(), "linux".into()];
    o.work_from = vec!["LATAM".into()];
    let id = store.upsert_opportunity(&o).await.unwrap().id();
    let pool = file_pool(&path).await;
    assert_eq!(matching(&pool, "org : acme").await, vec![id.0]);
    assert_eq!(
        matching(&pool, "\"c++\"").await,
        vec![id.0],
        "C++ is a word"
    );
    assert_eq!(matching(&pool, "place : latam").await, vec![id.0]);
    assert_eq!(matching(&pool, "back*").await, vec![id.0], "prefixes");

    // A collection that changes the title and a tag re-indexes the item.
    let mut changed = o.clone();
    changed.title = "Platform engineer".into();
    changed.tags = vec!["c++".into(), "kubernetes".into()];
    store.update_opportunity(id, &changed).await.unwrap();
    assert_eq!(matching(&pool, "backend").await, NONE);
    assert_eq!(matching(&pool, "platform").await, vec![id.0]);
    assert_eq!(matching(&pool, "linux").await, NONE);
    assert_eq!(matching(&pool, "kubernetes").await, vec![id.0]);

    // Manual corrections are searchable too.
    store
        .set_overrides(
            id,
            &[(sentri_core::Field::Title, "Staff SRE".into())],
            common::now(),
        )
        .await
        .unwrap();
    assert_eq!(matching(&pool, "sre").await, vec![id.0]);
    assert_eq!(matching(&pool, "platform").await, NONE);

    sqlx::query("DELETE FROM opportunities WHERE id = ?")
        .bind(id.0)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(matching(&pool, "sre").await, NONE);
    assert_eq!(matching(&pool, "kubernetes").await, NONE);
}

/// Many items: indexed search and combined filters agree with a plain scan
/// in Rust, and stay fast.
#[tokio::test]
async fn large_dataset_search_matches_a_plain_scan() {
    use sentri_core::{FeedQuery, FeedView, Kind, Modality, SortOrder};
    const N: usize = 2000;
    let words = [
        "rust", "python", "cloud", "linux", "react", "postgres", "docker",
    ];
    let categories = [
        Category::Job,
        Category::Hackathon,
        Category::Course,
        Category::Meetup,
    ];
    let modalities = [Modality::Online, Modality::InPerson, Modality::Hybrid];
    let store = Store::in_memory().await.unwrap();
    let mut all = Vec::new();
    for i in 0..N {
        let mut o = opp(
            &format!("https://big.example/{i}"),
            &format!("{} {} role {i}", words[i % 7], words[(i / 7) % 7]),
            categories[i % 4],
        );
        o.modality = modalities[i % 3];
        o.tags = vec![words[(i / 3) % 7].to_owned()];
        store.upsert_opportunity(&o).await.unwrap();
        all.push(o);
    }
    let query = FeedQuery {
        view: FeedView::All,
        text: Some("rust".into()),
        kinds: vec![Kind::Jobs, Kind::Hackathons],
        modalities: vec![Modality::Online],
        sort: SortOrder::Newest,
        ..FeedQuery::default()
    };
    let expected = all
        .iter()
        .filter(|o| o.title.contains("rust") || o.tags.iter().any(|t| t == "rust"))
        .filter(|o| matches!(o.category, Category::Job | Category::Hackathon))
        .filter(|o| o.modality == Modality::Online)
        .count();
    assert!(expected > 0);
    let started = std::time::Instant::now();
    let count = store.count_matching(&query, common::now()).await.unwrap();
    let listed = store.list(&query, common::now()).await.unwrap().len();
    assert_eq!((count, listed), (expected, expected));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );

    // Technologies (any of them) combined with the same filters, and the
    // grouped sorts over everything.
    let techs = FeedQuery {
        text: None,
        technologies: vec!["rust".into(), "docker".into()],
        ..query.clone()
    };
    let expected = all
        .iter()
        .filter(|o| {
            ["rust", "docker"]
                .iter()
                .any(|w| o.title.contains(w) || o.tags.iter().any(|t| t == w))
        })
        .filter(|o| matches!(o.category, Category::Job | Category::Hackathon))
        .filter(|o| o.modality == Modality::Online)
        .count();
    let started = std::time::Instant::now();
    assert_eq!(
        store.count_matching(&techs, common::now()).await.unwrap(),
        expected
    );
    for sort in [SortOrder::Category, SortOrder::Source] {
        let everything = FeedQuery {
            view: FeedView::All,
            sort,
            limit: Some(500),
            ..FeedQuery::default()
        };
        let listed = store.list(&everything, common::now()).await.unwrap();
        assert_eq!(listed.len(), 500);
        if sort == SortOrder::Category {
            assert!(
                listed
                    .windows(2)
                    .all(|w| w[0].opportunity.category.as_str()
                        <= w[1].opportunity.category.as_str())
            );
        }
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}
