//! Times GitHub › My Projects on synthetic data: no network, no account.
//!
//! ```text
//! cargo run --release -p sentri-app --example perf_github -- [repos] [days]
//! ```
//!
//! Seeds `repos` repositories (default 300) with an analysis each and
//! `days` daily snapshots (default 90) into a temporary database, then
//! times what the TUI does when the section opens (one offline read that
//! also builds the stack profile and the recommendations) and what it does
//! on each key press (filter and sort in memory).

use std::path::Path;
use std::time::Instant;

use chrono::{Duration, Utc};
use sentri_app::{Config, Sentri};
use sentri_core::github::{
    Analysis, Release, Repo, RepoFilter, RepoSort, StackProfile, filter, tech,
};
use sentri_storage::Store;

const STACKS: &[(&str, &[&str], &str)] = &[
    (
        "Rust",
        &["Cargo.toml", "Dockerfile", ".github/workflows/ci.yml"],
        "[dependencies]\ntokio = \"1\"\naxum = \"0.8\"\nsqlx = \"0.9\"\n",
    ),
    (
        "TypeScript",
        &["package.json", "tsconfig.json", "vite.config.ts"],
        r#"{"dependencies":{"react":"19","next":"16"},"devDependencies":{"vitest":"3"}}"#,
    ),
    (
        "Python",
        &["pyproject.toml", "Dockerfile", "docker-compose.yml"],
        "[project]\ndependencies = [\"fastapi\", \"sqlalchemy\", \"psycopg\"]\n",
    ),
    (
        "Go",
        &["go.mod", "Makefile"],
        "module x\n\nrequire (\n\tgithub.com/gin-gonic/gin v1.10.0\n)\n",
    ),
];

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
    let (language, ..) = STACKS[i % STACKS.len()];
    let age = i64::try_from(i).unwrap_or(0);
    Repo {
        id: age + 1,
        name: format!("project-{i}"),
        full_name: format!("me/project-{i}"),
        description: Some(format!("Synthetic repository number {i} for timing")),
        html_url: format!("https://github.com/me/project-{i}"),
        language: Some(language.to_owned()),
        topics: vec!["synthetic".into(), language.to_ascii_lowercase()],
        fork: i % 10 == 9,
        default_branch: "main".into(),
        license: i.is_multiple_of(3).then(|| "MIT".to_owned()),
        created_at: Some(now - Duration::days(30 + age * 3)),
        updated_at: Some(now - Duration::days(age % 400)),
        pushed_at: Some(now - Duration::days(age % 400)),
        stars: u64::try_from(i * 7 % 300).unwrap_or(0),
        forks: u64::try_from(i % 20).unwrap_or(0),
        open_issues: u64::try_from(i % 15).unwrap_or(0),
        ..Repo::default()
    }
}

fn analysis(i: usize, r: &Repo, now: chrono::DateTime<Utc>) -> Analysis {
    let (language, files, manifest) = STACKS[i % STACKS.len()];
    let mut paths: Vec<String> = files.iter().map(|f| (*f).to_owned()).collect();
    paths.extend((0..200).map(|n| format!("src/module_{n}.rs")));
    let manifests = vec![(files[0].to_owned(), manifest.to_owned())];
    let languages = vec![(language.to_owned(), 90_000), ("Shell".to_owned(), 2_000)];
    Analysis {
        analyzed_at: Some(now),
        pushed_at: r.pushed_at,
        technologies: tech::detect(tech::Contents {
            paths: &paths,
            manifests: &manifests,
            languages: &languages,
            topics: &r.topics,
        }),
        languages,
        releases: i
            .is_multiple_of(4)
            .then(|| Release {
                tag: "v1.0.0".into(),
                published_at: Some(now - Duration::days(200)),
                name: None,
                prerelease: false,
                url: None,
                summary: None,
            })
            .into_iter()
            .collect(),
        open_pulls: Some(u64::try_from(i % 5).unwrap_or(0)),
        weekly_commits: Some(
            (0..52)
                .map(|w| u32::try_from((i + w) % 9).unwrap_or(0))
                .collect(),
        ),
        tree_truncated: false,
    }
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let count: usize = args.next().map_or(300, |a| a.parse().expect("repos"));
    let days: i64 = args.next().map_or(90, |a| a.parse().expect("days"));
    let dir = tempfile::tempdir().expect("tempdir");
    let store = Store::open(&dir.path().join("perf.db"))
        .await
        .expect("store");
    let now = Utc::now();
    let repos: Vec<Repo> = (0..count).map(|i| repo(i, now)).collect();

    let started = Instant::now();
    for day in (0..days).rev() {
        store
            .save_github_repos("me", &repos, now - Duration::days(day))
            .await
            .expect("repos");
    }
    for (i, r) in repos.iter().enumerate() {
        store
            .save_github_analysis(r.id, &analysis(i, r, now), now)
            .await
            .expect("analysis");
    }
    println!(
        "seeded {count} repos, {days} days of snapshots in {:.2?}",
        started.elapsed()
    );

    let mut config =
        Config::parse("[github]\nusername = \"me\"\n", Path::new("perf")).expect("config");
    config.ui.cache_dir = Some(dir.path().join("images"));
    let app = Sentri::with_store(config, store, true).expect("app");
    let mut view = None;
    let started = Instant::now();
    let rounds = 10;
    for _ in 0..rounds {
        view = Some(app.github_projects().await.expect("view"));
    }
    println!(
        "{:<44} {:>9.2?}",
        "github_projects (open the section)",
        started.elapsed() / rounds
    );
    let view = view.expect("view");
    let since = (now - Duration::days(30)).date_naive();
    for (label, day) in [
        ("  store read, every snapshot", chrono::NaiveDate::MIN),
        ("  store read, growth window (what it uses)", since),
    ] {
        let started = Instant::now();
        for _ in 0..rounds {
            app.store()
                .github_projects_since("me", day)
                .await
                .expect("projects");
        }
        println!("{label:<44} {:>9.2?}", started.elapsed() / rounds);
    }
    time("StackProfile::build", 20, || {
        StackProfile::build(&view.projects, now)
    });
    for query in ["", "tech:docker", "is:active lang:rust", "project-1"] {
        let parsed = RepoFilter::parse(query);
        time(&format!("filter + sort {query:?}"), 50, || {
            let mut list: Vec<_> = view
                .projects
                .iter()
                .filter(|p| parsed.matches(p, now))
                .collect();
            filter::sort(&mut list, RepoSort::Activity);
            list.len()
        });
    }
}
