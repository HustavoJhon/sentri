//! Times GitHub › Open Source and Contributions on synthetic data: no
//! network, no account.
//!
//! ```text
//! cargo run --release -p sentri-app --example perf_open_source -- [stars] [issues]
//! ```
//!
//! Seeds `stars` starred projects (default 500) with activity and `issues`
//! cached issues (default 1000) into a temporary database, plus a small My
//! Projects profile, then times what opening the tabs does (one offline
//! read that also scores every issue and builds suggestions) and what each
//! key press does (filter and sort in memory).

use std::path::Path;
use std::time::Instant;

use chrono::{Duration, Utc};
use sentri_app::{Config, Sentri};
use sentri_core::github::contrib::{self, ContribFilter, ContribSort};
use sentri_core::github::oss::{self, OssFilter, OssSort, RecentActivity};
use sentri_core::github::{Analysis, Issue, Release, Repo, RepoActivity};
use sentri_storage::Store;

const LANGUAGES: &[&str] = &["Rust", "TypeScript", "Python", "Go", "C++"];

fn time<T>(label: &str, rounds: u32, mut f: impl FnMut() -> T) -> T {
    let mut out = f();
    let started = Instant::now();
    for _ in 0..rounds {
        out = f();
    }
    println!("{label:<44} {:>9.2?}", started.elapsed() / rounds);
    out
}

fn repo(i: usize, now: chrono::DateTime<Utc>) -> Repo {
    let n = i64::try_from(i).unwrap_or(0);
    Repo {
        id: 1000 + n,
        name: format!("project-{i}"),
        full_name: format!("org-{}/project-{i}", i % 50),
        html_url: format!("https://github.com/org-{}/project-{i}", i % 50),
        description: Some(format!("A {} library number {i}", LANGUAGES[i % 5])),
        language: Some(LANGUAGES[i % LANGUAGES.len()].into()),
        topics: vec!["cli".into(), "http".into(), "async".into()],
        pushed_at: Some(now - Duration::days(n % 400)),
        archived: i.is_multiple_of(37),
        stars: u64::try_from(i * 13).unwrap_or(0),
        ..Repo::default()
    }
}

#[tokio::main]
#[expect(
    clippy::too_many_lines,
    reason = "a linear benchmark script: seed, then time"
)]
async fn main() {
    let mut args = std::env::args().skip(1);
    let stars: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(500);
    let issues: usize = args.next().and_then(|a| a.parse().ok()).unwrap_or(1000);
    let dir = tempfile::tempdir().expect("temporary directory");
    let mut config = Config::parse(
        "[github]\nusername = \"me\"\nauto_sync = false\n",
        Path::new("perf"),
    )
    .expect("config");
    config.storage.database = Some(dir.path().join("perf.db"));
    let store = Store::open(&dir.path().join("perf.db"))
        .await
        .expect("database");
    let app = Sentri::with_store(config, store, true).expect("app");
    let now = Utc::now();

    // My Projects profile: a few analyzed repositories.
    let own: Vec<Repo> = (0..20)
        .map(|i| Repo {
            id: i64::try_from(i).unwrap() + 1,
            full_name: format!("me/own-{i}"),
            name: format!("own-{i}"),
            language: Some(LANGUAGES[i % 3].into()),
            pushed_at: Some(now - Duration::days(i64::try_from(i).unwrap())),
            ..Repo::default()
        })
        .collect();
    app.store()
        .save_github_repos("me", &own, now)
        .await
        .expect("own repos");
    for r in &own {
        let analysis = Analysis {
            analyzed_at: Some(now),
            pushed_at: r.pushed_at,
            languages: vec![(r.language.clone().unwrap(), 10_000)],
            ..Analysis::default()
        };
        app.store()
            .save_github_analysis(r.id, &analysis, now)
            .await
            .expect("analysis");
    }

    let started = Instant::now();
    let repos: Vec<Repo> = (0..stars).map(|i| repo(i, now)).collect();
    for chunk in repos.chunks(100) {
        let page: Vec<_> = chunk.iter().map(|r| (r.clone(), Some(now))).collect();
        app.store()
            .save_github_stars("me", &page, now)
            .await
            .expect("stars");
    }
    for r in &repos {
        let activity = RepoActivity {
            checked_at: Some(now),
            pushed_at: r.pushed_at,
            releases: (0..10)
                .map(|k| Release {
                    tag: format!("v1.{k}.0"),
                    name: None,
                    published_at: Some(now - Duration::days(k * 30)),
                    prerelease: false,
                    url: None,
                    summary: Some("Fixes and improvements".into()),
                })
                .collect(),
            weekly_commits: Some((0..52).collect()),
            recent: Some(RecentActivity {
                days: 90,
                issues_opened: 12,
                issues_closed: 9,
                pulls_opened: 7,
                pulls_merged: 5,
                people: 8,
                capped: false,
            }),
        };
        app.store()
            .save_oss_activity(r.id, &activity, now)
            .await
            .expect("activity");
    }
    let found: Vec<(Issue, Option<String>)> = (0..issues)
        .map(|i| {
            let r = &repos[i % repos.len().max(1)];
            (
                Issue {
                    id: 100_000 + i64::try_from(i).unwrap(),
                    number: u64::try_from(i).unwrap(),
                    repo: r.full_name.clone(),
                    title: format!("Improve the docs of module {i}"),
                    excerpt: Some("Some context about the change".into()),
                    url: format!("{}/issues/{i}", r.html_url),
                    labels: vec![if i % 2 == 0 {
                        "good first issue".into()
                    } else {
                        "help wanted".into()
                    }],
                    open: true,
                    created_at: Some(now - Duration::days(i64::try_from(i % 60).unwrap())),
                    updated_at: Some(now - Duration::days(i64::try_from(i % 10).unwrap())),
                    ..Issue::default()
                },
                r.language.clone(),
            )
        })
        .collect();
    app.store()
        .save_github_issues(&found, now)
        .await
        .expect("issues");
    println!(
        "seeded {stars} starred projects and {issues} issues in {:.2?}",
        started.elapsed()
    );

    let rounds = 10;
    let started = Instant::now();
    let mut view = None;
    for _ in 0..rounds {
        view = Some(app.open_source().await.expect("view"));
    }
    println!(
        "{:<44} {:>9.2?}",
        "open the tabs (open_source)",
        started.elapsed() / rounds
    );
    let view = view.expect("view");
    println!(
        "  {} projects, {} scored issues, {} suggestions",
        view.repos.len(),
        view.contributions.len(),
        view.suggestions.len()
    );
    let started = Instant::now();
    for _ in 0..rounds {
        let _ = app.store().oss_repos("me").await.expect("repos");
    }
    println!(
        "{:<44} {:>9.2?}",
        "  SQLite: projects with activity",
        started.elapsed() / rounds
    );
    let started = Instant::now();
    for _ in 0..rounds {
        let _ = app
            .store()
            .github_contributions(now - Duration::days(14))
            .await
            .expect("issues");
    }
    println!(
        "{:<44} {:>9.2?}",
        "  SQLite: issues with marks and metadata",
        started.elapsed() / rounds
    );

    for (label, query) in [
        (
            "filter projects (is:active lang:rust)",
            "is:active lang:rust",
        ),
        ("filter projects (free word)", "library"),
    ] {
        time(label, 100, || {
            let parsed = OssFilter::parse(query);
            let mut list: Vec<_> = view
                .repos
                .iter()
                .filter(|r| parsed.matches(r, view.now))
                .collect();
            oss::sort(&mut list, OssSort::Activity);
            list.len()
        });
    }
    for (label, query) in [
        ("filter issues (is:gfi)", "is:gfi"),
        ("filter issues (free word)", "docs"),
    ] {
        time(label, 100, || {
            let parsed = ContribFilter::parse(query);
            let mut list: Vec<_> = view
                .contributions
                .iter()
                .filter(|s| {
                    parsed.matches(
                        &s.contribution,
                        &s.score,
                        view.relation(&s.contribution.issue.repo),
                        view.now,
                    )
                })
                .map(|s| (&s.contribution, &s.score))
                .collect();
            contrib::sort(&mut list, ContribSort::Score);
            list.len()
        });
    }
}
