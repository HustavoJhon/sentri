//! Times search and filter queries on a database made by `perf_seed`.
//!
//! ```text
//! cargo run --release -p sentri-storage --example perf_search -- <db-path> [runs]
//! ```
//!
//! For each query: matching items (counted by SQLite) and the median time to
//! list the first 500, as the TUI does. For comparison, the same words are
//! also searched with the `LIKE '%word%'` scan used before the FTS5 index
//! (migration 0008).

use std::time::{Duration, Instant};

use chrono::Utc;
use sentri_core::{DateFilter, FeedQuery, FeedView, ItemStatus, Kind, SortOrder};
use sentri_storage::Store;
use sqlx::sqlite::SqliteConnectOptions;

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn query(text: Option<&str>) -> FeedQuery {
    FeedQuery {
        view: FeedView::All,
        text: text.map(str::to_owned),
        sort: SortOrder::Newest,
        limit: Some(500),
        ..FeedQuery::default()
    }
}

/// The search as it was before migration 0008: every word in title,
/// summary, location or tags, by substring.
async fn like_scan(pool: &sqlx::SqlitePool, words: &[&str]) -> i64 {
    let mut sql = String::from("SELECT COUNT(*) FROM opportunities o WHERE 1 = 1");
    for _ in words {
        sql.push_str(
            " AND (o.title LIKE ?1 OR COALESCE(o.summary, '') LIKE ?1 OR COALESCE(o.location, '') LIKE ?1
               OR EXISTS (SELECT 1 FROM opportunity_tags t WHERE t.opportunity_id = o.id AND t.tag LIKE ?1))",
        );
    }
    // One bound pattern per word, in order.
    let sql = sql
        .split("?1")
        .enumerate()
        .map(|(i, part)| {
            if i == 0 {
                part.to_owned()
            } else {
                format!("?{}{part}", (i - 1) / 4 + 1)
            }
        })
        .collect::<String>();
    let mut q = sqlx::query_scalar(sqlx::AssertSqlSafe(sql));
    for word in words {
        q = q.bind(format!("%{word}%"));
    }
    q.fetch_one(pool).await.unwrap()
}

fn cases() -> Vec<(&'static str, FeedQuery)> {
    vec![
        ("no search (newest 500)", query(None)),
        ("rust", query(Some("rust"))),
        ("ru (prefix while typing)", query(Some("ru"))),
        ("rust cloud", query(Some("rust cloud"))),
        ("tag:kubernetes", query(Some("tag:kubernetes"))),
        ("\"open source\"", query(Some("\"open source\""))),
        (
            "rust + kind events + next 30 days",
            FeedQuery {
                kinds: vec![Kind::Events, Kind::Hackathons],
                date: Some(DateFilter::Next30Days),
                ..query(Some("rust"))
            },
        ),
        (
            "technologies rust or go or python",
            FeedQuery {
                technologies: vec!["rust".into(), "go".into(), "python".into()],
                ..query(None)
            },
        ),
        (
            "tech rust + search cloud + read",
            FeedQuery {
                technologies: vec!["rust".into()],
                statuses: vec![ItemStatus::Read],
                ..query(Some("cloud"))
            },
        ),
        (
            "global (open to anyone)",
            FeedQuery {
                worldwide: true,
                ..query(None)
            },
        ),
        (
            "sort by category",
            FeedQuery {
                sort: SortOrder::Category,
                ..query(None)
            },
        ),
        (
            "sort by source",
            FeedQuery {
                sort: SortOrder::Source,
                ..query(None)
            },
        ),
        (
            "status saved or favorite",
            FeedQuery {
                statuses: vec![ItemStatus::Saved, ItemStatus::Favorite],
                ..query(None)
            },
        ),
        (
            "soonest, upcoming dates",
            FeedQuery {
                sort: SortOrder::Soonest,
                date: Some(DateFilter::Upcoming),
                ..query(None)
            },
        ),
    ]
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: perf_search <db> [runs]");
    let runs: usize = args.next().map_or(15, |r| r.parse().expect("runs"));
    let store = Store::open(std::path::Path::new(&path)).await.unwrap();
    let pool = sqlx::SqlitePool::connect_with(SqliteConnectOptions::new().filename(&path))
        .await
        .unwrap();
    let now = Utc::now();
    let total = store.count().await.unwrap();
    println!("{path}: {total} items, median of {runs} runs\n");
    println!("{:<44} {:>8} {:>10}", "query", "matches", "list ms");

    let cases = cases();
    for (name, q) in &cases {
        let matches = store.count_matching(q, now).await.unwrap();
        let mut times = Vec::new();
        for _ in 0..runs {
            let started = Instant::now();
            let items = store.list(q, now).await.unwrap();
            times.push(started.elapsed());
            std::hint::black_box(items);
        }
        println!("{name:<44} {matches:>8} {:>10.2}", median(times));
    }

    println!("\nbefore (LIKE scan, count only)");
    for words in [&["rust"][..], &["ru"], &["rust", "cloud"]] {
        let mut times = Vec::new();
        let mut matches = 0;
        for _ in 0..runs {
            let started = Instant::now();
            matches = like_scan(&pool, words).await;
            times.push(started.elapsed());
        }
        println!(
            "{:<44} {matches:>8} {:>10.2}",
            words.join(" "),
            median(times)
        );
    }
    println!("\nFTS5 (count only)");
    for text in ["rust", "ru", "rust cloud"] {
        let q = query(Some(text));
        let mut times = Vec::new();
        let mut matches = 0;
        for _ in 0..runs {
            let started = Instant::now();
            matches = store.count_matching(&q, now).await.unwrap();
            times.push(started.elapsed());
        }
        println!("{text:<44} {matches:>8} {:>10.2}", median(times));
    }
}
