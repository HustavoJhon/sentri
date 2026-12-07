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

/// Runs a future to completion on the current runtime.
fn futures_lite<F: std::future::Future>(f: F) -> F::Output {
    tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(f))
}
