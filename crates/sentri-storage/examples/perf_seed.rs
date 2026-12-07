//! Fills a SENTRI database with synthetic items, for performance testing.
//!
//! ```text
//! cargo run --release -p sentri-storage --example perf_seed -- <db-path> <count>
//! ```
//!
//! Items go through the real insertion path (deduplication, tags, detected
//! snapshot, sightings), so the run also measures write throughput. About
//! three in four items are news, as in a typical installation, and a few
//! percent carry likes, saves or dismissals. The output is deterministic for
//! a given count.

use std::time::Instant;

use chrono::{Duration, Utc};
use sentri_core::{
    Action, CanonicalUrl, Category, ContentKind, Cost, Flag, Modality, Opportunity, OpportunityId,
    SourceKind,
};
use sentri_storage::Store;

const WORDS: &[&str] = &[
    "rust",
    "python",
    "cloud",
    "ai",
    "data",
    "security",
    "devops",
    "frontend",
    "backend",
    "mobile",
    "kubernetes",
    "linux",
    "open",
    "source",
    "community",
    "startup",
    "design",
    "research",
    "robotics",
    "blockchain",
    "web",
    "systems",
    "compiler",
    "database",
    "network",
    "game",
];

const CATEGORIES: &[Category] = &[
    Category::Event,
    Category::Conference,
    Category::Workshop,
    Category::Meetup,
    Category::Course,
    Category::Hackathon,
    Category::Scholarship,
    Category::Volunteering,
    Category::Job,
    Category::Internship,
    Category::OpenSource,
    Category::Community,
    Category::CallForSpeakers,
];

/// Small deterministic generator (no extra dependency).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        let i = usize::try_from(self.next()).unwrap_or(0) % items.len();
        &items[i]
    }
}

fn synthetic(n: usize, rng: &mut Lcg) -> Opportunity {
    let now = Utc::now();
    let url = CanonicalUrl::parse(&format!("https://perf.example/item/{n}"))
        .expect("static URL is valid");
    let words: Vec<&str> = (0..6).map(|_| *rng.pick(WORDS)).collect();
    let title = format!("{} {} {} #{n}", words[0], words[1], words[2]);
    let age = Duration::minutes(i64::try_from(rng.next() % (60 * 24 * 120)).unwrap_or(0));
    let mut o = Opportunity::new(
        SourceKind::Rss,
        &format!("perf-source-{}", n % 40),
        url.as_str(),
        &url,
        &title,
        now - age,
    );
    o.summary = Some(format!(
        "Synthetic item about {} and {} for {}. {}",
        words[3],
        words[4],
        words[5],
        "Lorem ipsum dolor sit amet, consectetur adipiscing elit. ".repeat(3)
    ));
    o.tags = words[..3].iter().map(|w| (*w).to_owned()).collect();
    o.tags.dedup();
    if n.is_multiple_of(4) {
        o.category = *rng.pick(CATEGORIES);
        o.modality = *rng.pick(&Modality::ALL);
        o.cost = if n.is_multiple_of(3) {
            Cost::Free
        } else {
            Cost::Unknown
        };
        o.location = Some("Lima, Peru".into());
        let ahead = Duration::days(i64::try_from(rng.next() % 90).unwrap_or(0) - 20);
        o.dates.deadline = Some(now + ahead);
        o.dates.starts_at = Some(now + ahead + Duration::days(3));
    } else {
        o.content = ContentKind::News;
        o.dates.published_at = Some(now - age);
    }
    o
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (Some(path), Some(count)) = (args.next(), args.next()) else {
        eprintln!("usage: perf_seed <db-path> <count>");
        std::process::exit(2);
    };
    let count: usize = count.parse().expect("count must be a number");
    let store = Store::open(std::path::Path::new(&path))
        .await
        .expect("cannot open the database");
    let mut rng = Lcg(42);
    let started = Instant::now();
    let mut ids = Vec::with_capacity(count);
    for n in 0..count {
        let upsert = store
            .upsert_opportunity(&synthetic(n, &mut rng))
            .await
            .expect("insert failed");
        ids.push(upsert.id());
    }
    let inserted = started.elapsed();
    let now = Utc::now();
    for (n, id) in ids.iter().enumerate() {
        let flag = match n % 50 {
            0 => Flag::Liked,
            1 => Flag::Saved,
            2 => Flag::Dismissed,
            _ => continue,
        };
        store
            .apply_action(OpportunityId(id.0), Action::Set(flag), now)
            .await
            .expect("interaction failed");
    }
    #[allow(clippy::cast_precision_loss)]
    let per_item = inserted.as_secs_f64() * 1e6 / count.max(1) as f64;
    println!(
        "seeded {count} items in {:.2?} ({per_item:.0} µs per item); total {}",
        inserted,
        store.count().await.unwrap_or_default()
    );
    // Checkpoints the WAL, so the database is a single file to copy.
    store.close().await;
}
