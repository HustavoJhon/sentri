//! Times the ranking hot path on a real or seeded database.
//!
//! ```text
//! cargo run --release -p sentri-app --example perf_rank -- <config.toml>
//! ```
//!
//! Loads every item once, then times relevance scoring for the configured
//! profile and for parts of it, so a regression in one rule shows up.

use std::time::Instant;

use chrono::Utc;
use sentri_app::{Config, Sentri, rank};
use sentri_core::{Affinity, FeedQuery, FeedView, Profile, SortOrder};

fn time<T>(label: &str, rounds: u32, mut f: impl FnMut() -> T) -> T {
    let mut out = f();
    let started = Instant::now();
    for _ in 0..rounds {
        out = f();
    }
    println!("{label:<34} {:>9.2?}", started.elapsed() / rounds);
    out
}

#[tokio::main]
async fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: perf_rank <config.toml>");
    let config = Config::load(std::path::Path::new(&path)).expect("config");
    let app = Sentri::open(config.clone()).await.expect("open");
    let now = Utc::now();
    let all = FeedQuery {
        view: FeedView::All,
        sort: SortOrder::Newest,
        ..FeedQuery::default()
    };
    let items = time("store.list (all)", 3, || {
        futures_lite(app.store().list(&all, now)).expect("list")
    });
    println!("items: {}", items.len());
    let query = FeedQuery::default();
    let affinity = Affinity::default();
    let profile = config.profile.clone();
    let rounds = 3;
    time("rank (configured profile)", rounds, || {
        rank(
            items.clone(),
            &query,
            &profile,
            &config.discovery,
            &config.scoring,
            &affinity,
            now,
        )
        .len()
    });
    // The GitHub profile as stored, or a synthetic one of 40 technologies.
    let stack = app
        .match_profile()
        .await
        .ok()
        .flatten()
        .unwrap_or_else(synthetic_stack);
    println!("profile technologies: {}", stack.techs.len());
    time("rank (profile + GitHub stack)", rounds, || {
        let scorer = sentri_core::scoring::Scorer {
            profile: &profile,
            discovery: &config.discovery,
            weights: &config.scoring,
            affinity: &affinity,
            stack: Some(&stack),
            now,
        };
        let mut ranker = sentri_app::ranking::Ranker::new(&query, &scorer);
        for item in items.clone() {
            ranker.push(item);
        }
        ranker.finish().len()
    });
    time("rank (empty profile)", rounds, || {
        rank(
            items.clone(),
            &query,
            &Profile::default(),
            &config.discovery,
            &config.scoring,
            &affinity,
            now,
        )
        .len()
    });
    time("clone only", rounds, || items.clone().len());
    time("haystack only", rounds, || {
        items
            .iter()
            .map(|i| i.opportunity.haystack().len())
            .sum::<usize>()
    });
    time("geo::located only", rounds, || {
        items
            .iter()
            .map(|i| sentri_core::geo::located(&i.opportunity).countries.len())
            .sum::<usize>()
    });
    time("location_terms only", rounds, || {
        items
            .iter()
            .map(|_| profile.location_terms().len())
            .sum::<usize>()
    });
}

fn synthetic_stack() -> sentri_core::github::TechProfile {
    use sentri_core::github::{ProfileTech, Tier};
    let names = [
        "Rust",
        "TypeScript",
        "Python",
        "Go",
        "PostgreSQL",
        "Docker",
        "React",
        "Svelte",
        "Kubernetes",
        "Redis",
        "SQLite",
        "Tokio",
        "Axum",
        "Django",
        "FastAPI",
        "Vue",
        "Terraform",
        "GraphQL",
        "Kafka",
        "MongoDB",
        "Elixir",
        "Phoenix",
        "Java",
        "Spring",
        "Kotlin",
        "Swift",
        "Flutter",
        "Dart",
        "Node.js",
        "Deno",
        "Bun",
        "Nginx",
        "Linux",
        "AWS",
        "GCP",
        "Azure",
        "Tailwind",
        "Vite",
        "Prisma",
        "Supabase",
    ];
    let tiers = [
        Tier::Predominant,
        Tier::Recurrent,
        Tier::Detected,
        Tier::Mentioned,
    ];
    sentri_core::github::TechProfile {
        techs: names
            .iter()
            .zip(tiers.iter().cycle())
            .map(|(name, tier)| ProfileTech {
                id: name.to_lowercase(),
                name: (*name).to_owned(),
                kind: None,
                tier: *tier,
                active: true,
                repos: 2,
                projects: vec!["a".into(), "b".into()],
                terms: vec![name.to_lowercase()],
            })
            .collect(),
        ..Default::default()
    }
}

/// Runs a future to completion on the current runtime.
fn futures_lite<F: std::future::Future>(f: F) -> F::Output {
    tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(f))
}
