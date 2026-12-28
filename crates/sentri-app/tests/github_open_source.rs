//! GitHub › Explore, Open Source and Contributions against a mock GitHub: stars and
//! activity, conditional requests, issue search and scoring, local choices,
//! the separate search quota, rate limits and offline reading. No real
//! account or network is used.

use std::path::Path;

use chrono::{Duration, Utc};
use sentri_app::{Config, OssScope, Sentri};
use sentri_core::github::{Analysis, Mark, Pulse, Repo, Track};
use sentri_sources::GitHubApi;
use sentri_storage::Store;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn app() -> Sentri {
    let mut config = Config::parse(
        "[github]\nusername = \"me\"\nauto_sync = true\n",
        Path::new("test"),
    )
    .unwrap();
    config.ui.cache_dir = Some(tempfile::tempdir().unwrap().keep().join("images"));
    Sentri::with_store(config, Store::in_memory().await.unwrap(), true).unwrap()
}

fn api(app: &Sentri, server: &MockServer) -> GitHubApi {
    let base = format!("{}/", server.uri());
    GitHubApi::with_bases(app.http().clone(), &base, &format!("{base}raw/"), None).unwrap()
}

fn json(body: &str, remaining: u32) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_raw(body.as_bytes().to_vec(), "application/json")
        .insert_header("x-ratelimit-limit", "60")
        .insert_header("x-ratelimit-remaining", remaining.to_string().as_str())
        .insert_header("x-ratelimit-reset", "1900000000")
}

fn days_ago(days: i64) -> String {
    (Utc::now() - Duration::days(days))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn stars() -> String {
    format!(
        r#"[
  {{"starred_at": "{}", "repo": {{"id": 10, "name": "axum", "full_name": "tokio-rs/axum",
   "html_url": "https://github.com/tokio-rs/axum", "language": "Rust", "topics": ["http"],
   "stargazers_count": 20000, "pushed_at": "{}"}}}},
  {{"starred_at": "{}", "repo": {{"id": 11, "name": "old", "full_name": "someone/old",
   "html_url": "https://github.com/someone/old", "archived": true, "pushed_at": "2022-01-01T00:00:00Z"}}}}
]"#,
        days_ago(30),
        days_ago(2),
        days_ago(60)
    )
}

async fn mount_activity(server: &MockServer, expect: u64) {
    let release = format!(
        r#"[{{"tag_name": "v0.9.0", "published_at": "{}", "html_url": "https://github.com/tokio-rs/axum/releases/tag/v0.9.0", "body": "Fixes"}}]"#,
        days_ago(3)
    );
    let routes: [(&str, String); 3] = [
        ("/repos/tokio-rs/axum/releases", release),
        (
            "/repos/tokio-rs/axum/stats/participation",
            r#"{"all": [1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,5,5,5]}"#.into(),
        ),
        (
            "/repos/tokio-rs/axum/issues",
            format!(
                r#"[{{"number": 1, "created_at": "{}", "user": {{"login": "ana"}}}}]"#,
                days_ago(5)
            ),
        ),
    ];
    for (route, body) in routes {
        Mock::given(path(route))
            .respond_with(json(&body, 50))
            .expect(expect)
            .mount(server)
            .await;
    }
    // The archived project is checked once too.
    for route in [
        "/repos/someone/old/releases",
        "/repos/someone/old/stats/participation",
        "/repos/someone/old/issues",
    ] {
        Mock::given(path(route))
            .respond_with(json("[]", 50))
            .expect(expect)
            .mount(server)
            .await;
    }
}

#[tokio::test]
async fn stars_and_activity_sync_then_read_offline_with_local_tracking() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/starred"))
        .and(header("accept", "application/vnd.github.star+json"))
        .respond_with(json(&stars(), 55).insert_header("etag", "W/\"s1\""))
        .expect(1)
        .mount(&server)
        .await;
    mount_activity(&server, 1).await;
    let app = app().await;
    let report = app
        .sync_open_source_with(&api(&app, &server), OssScope::Projects)
        .await
        .unwrap();
    assert_eq!(report.starred, 2);
    assert_eq!(report.activity_checked, 2);
    assert_eq!(report.activity_pending, 0);
    drop(server); // Everything below reads SQLite only.

    let view = app.open_source().await.unwrap();
    assert_eq!(view.repos.len(), 2);
    assert!(view.stars_sync.synced_at.is_some());
    assert_eq!(view.core.rate_remaining, Some(50), "core quota shared");
    let axum = view.repo(10).unwrap();
    assert_eq!(axum.pulse(view.now), Pulse::VeryActive);
    let activity = axum.activity.as_ref().unwrap();
    assert_eq!(activity.releases[0].tag, "v0.9.0");
    assert_eq!(activity.recent.as_ref().unwrap().issues_opened, 1);
    assert_eq!(view.repo(11).unwrap().pulse(view.now), Pulse::Archived);

    // Local choices, never sent to GitHub (the server is gone).
    let repo = axum.repo.clone();
    app.track_repo(&repo, Some(Track::Following)).await.unwrap();
    app.note_repo(&repo, Some("try the new router"))
        .await
        .unwrap();
    let old = view.repo(11).unwrap().repo.clone();
    app.track_repo(&old, Some(Track::Ignored)).await.unwrap();
    let view = app.open_source().await.unwrap();
    let axum = view.repo(10).unwrap();
    assert!(axum.following());
    assert_eq!(axum.tracking.note.as_deref(), Some("try the new router"));
    assert!(view.repo(11).unwrap().ignored());
    assert!(
        view.suggestions
            .iter()
            .all(|s| !s.title.contains("someone/old") && !s.why.contains("someone/old")),
        "ignored projects are never suggested"
    );
}

#[tokio::test]
async fn unchanged_stars_and_fresh_activity_cost_one_request() {
    let server = MockServer::start().await;
    Mock::given(path("/users/me/starred"))
        .and(header("if-none-match", "W/\"s1\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/users/me/starred"))
        .respond_with(json(&stars(), 55).insert_header("etag", "W/\"s1\""))
        .expect(1)
        .mount(&server)
        .await;
    mount_activity(&server, 1).await;
    let app = app().await;
    let api = api(&app, &server);
    app.sync_open_source_with(&api, OssScope::Projects)
        .await
        .unwrap();
    let again = app
        .sync_open_source_with(&api, OssScope::Projects)
        .await
        .unwrap();
    assert!(again.stars_unchanged);
    assert_eq!(again.starred, 2, "counted from SQLite");
    assert_eq!(again.activity_checked, 0, "activity is fresh");
    assert_eq!(
        app.open_source().await.unwrap().repos.len(),
        2,
        "nothing lost"
    );
}

#[tokio::test]
async fn removed_stars_hide_projects_unless_followed() {
    let server = MockServer::start().await;
    let app = app().await;
    let api = api(&app, &server);
    Mock::given(path("/users/me/starred"))
        .respond_with(json(&stars(), 55))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    mount_activity(&server, 1).await;
    app.sync_open_source_with(&api, OssScope::Projects)
        .await
        .unwrap();
    let axum = app
        .open_source()
        .await
        .unwrap()
        .repo(10)
        .unwrap()
        .repo
        .clone();
    app.track_repo(&axum, Some(Track::Following)).await.unwrap();
    // Both stars removed on GitHub.
    Mock::given(path("/users/me/starred"))
        .respond_with(json("[]", 54))
        .mount(&server)
        .await;
    let report = app
        .sync_open_source_with(&api, OssScope::Projects)
        .await
        .unwrap();
    assert_eq!(report.unstarred, 2);
    let view = app.open_source().await.unwrap();
    assert_eq!(view.repos.len(), 1);
    assert!(!view.repos[0].starred && view.repos[0].following());
}

/// My Projects data: a Rust repository, so the profile knows Rust.
async fn seed_profile(app: &Sentri) {
    let now = Utc::now();
    let repo = Repo {
        id: 1,
        name: "tool".into(),
        full_name: "me/tool".into(),
        html_url: "https://github.com/me/tool".into(),
        language: Some("Rust".into()),
        pushed_at: Some(now - Duration::days(1)),
        ..Repo::default()
    };
    app.store()
        .save_github_repos("me", &[repo], now)
        .await
        .unwrap();
    let analysis = Analysis {
        analyzed_at: Some(now),
        pushed_at: Some(now - Duration::days(1)),
        languages: vec![("Rust".into(), 10_000)],
        ..Analysis::default()
    };
    app.store()
        .save_github_analysis(1, &analysis, now)
        .await
        .unwrap();
}

fn search_results() -> String {
    format!(
        r#"{{"total_count": 4, "incomplete_results": false, "items": [
  {{"id": 100, "number": 7, "title": "Document the router", "state": "open",
   "html_url": "https://github.com/tokio-rs/axum/issues/7", "comments": 1,
   "labels": [{{"name": "good first issue"}}], "assignees": [],
   "created_at": "{a}", "updated_at": "{a}", "body": "Docs needed"}},
  {{"id": 101, "number": 8, "title": "A PR", "state": "open",
   "html_url": "https://github.com/tokio-rs/axum/pull/8", "pull_request": {{}}}},
  {{"id": 102, "number": 9, "title": "Wontfix thing", "state": "open",
   "html_url": "https://github.com/x/y/issues/9", "labels": [{{"name": "help wanted"}}, {{"name": "wontfix"}}],
   "created_at": "{a}", "updated_at": "{a}"}},
  {{"id": 103, "number": 3, "title": "My own issue", "state": "open",
   "html_url": "https://github.com/me/tool/issues/3", "labels": [{{"name": "help wanted"}}],
   "created_at": "{a}", "updated_at": "{a}"}}
]}}"#,
        a = days_ago(1)
    )
}

#[tokio::test]
async fn issue_search_scores_against_the_profile_and_keeps_marks() {
    let server = MockServer::start().await;
    Mock::given(path("/search/issues"))
        .and(query_param("per_page", "50"))
        .respond_with(
            json(&search_results(), 9)
                .insert_header("x-ratelimit-limit", "10")
                .insert_header("x-ratelimit-resource", "search"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/repos/tokio-rs/axum"))
        .respond_with(json(
            r#"{"id": 10, "name": "axum", "full_name": "tokio-rs/axum",
                "html_url": "https://github.com/tokio-rs/axum", "language": "Rust",
                "pushed_at": "2026-12-01T00:00:00Z"}"#,
            49,
        ))
        .mount(&server)
        .await;
    Mock::given(path("/repos/x/y"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let app = app().await;
    seed_profile(&app).await;
    let report = app
        .sync_open_source_with(&api(&app, &server), OssScope::Contributions)
        .await
        .unwrap();
    assert!(report.searches >= 1, "{report:?}");
    assert_eq!(report.search.unwrap().limit, 10);
    assert_eq!(report.enriched, 1, "{report:?}");
    drop(server);

    let view = app.open_source().await.unwrap();
    let ids: Vec<i64> = view
        .contributions
        .iter()
        .map(|s| s.contribution.issue.id)
        .collect();
    assert!(!ids.contains(&101), "pull requests never stored");
    assert!(
        !ids.contains(&103),
        "your own repositories are not opportunities"
    );
    let docs = view
        .contributions
        .iter()
        .find(|s| s.contribution.issue.id == 100)
        .unwrap();
    assert!(docs.score.points > 0);
    assert!(
        docs.score.factors.iter().any(|f| f.text.contains("Rust")),
        "{:?}",
        docs.score.factors
    );
    assert_eq!(docs.contribution.repo.as_ref().unwrap().id, 10, "enriched");
    let wontfix = view
        .contributions
        .iter()
        .find(|s| s.contribution.issue.id == 102)
        .unwrap();
    assert!(!sentri_core::github::contrib::listable(
        &wontfix.contribution
    ));

    app.mark_issue(100, Some(Mark::Saved)).await.unwrap();
    app.note_issue(100, Some("ask the maintainers first"))
        .await
        .unwrap();
    let view = app.open_source().await.unwrap();
    let saved = view
        .contributions
        .iter()
        .find(|s| s.contribution.issue.id == 100)
        .unwrap();
    assert!(saved.contribution.saved());
    assert_eq!(
        saved.contribution.mark.note.as_deref(),
        Some("ask the maintainers first")
    );
}

#[tokio::test]
async fn a_spent_search_quota_waits_and_leaves_the_core_quota_alone() {
    let server = MockServer::start().await;
    Mock::given(path("/search/issues"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-limit", "10")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", "1900000000")
                .insert_header("x-ratelimit-resource", "search"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let app = app().await;
    seed_profile(&app).await;
    let api = api(&app, &server);
    let error = app
        .sync_open_source_with(&api, OssScope::Contributions)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("rate limited"), "{error}");
    // A manual retry is refused without asking GitHub (expect(1) above).
    let again = app
        .sync_open_source_with(&api, OssScope::Contributions)
        .await
        .unwrap_err();
    assert!(again.to_string().contains("rate limited"), "{again}");
    let view = app.open_source().await.unwrap();
    assert_eq!(view.issues_sync.rate_remaining, Some(0));
    assert!(view.issues_sync.last_error.is_some());
    assert_ne!(view.core.rate_remaining, Some(0), "core quota untouched");
    assert!(!app.open_source_due(OssScope::Contributions).await.unwrap());
}

#[tokio::test]
async fn a_core_rate_limit_blocks_both_scopes_until_reset() {
    let server = MockServer::start().await;
    Mock::given(path("/users/me/starred"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", "1900000000"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let app = app().await;
    let api = api(&app, &server);
    assert!(
        app.sync_open_source_with(&api, OssScope::Projects)
            .await
            .is_err()
    );
    for scope in [OssScope::Projects, OssScope::Contributions] {
        let error = app.sync_open_source_with(&api, scope).await.unwrap_err();
        assert!(error.to_string().contains("rate limited"), "{error}");
    }
    let view = app.open_source().await.unwrap();
    assert_eq!(view.core.rate_remaining, Some(0));
    assert!(view.stars_sync.backing_off(Utc::now()));
}

#[tokio::test]
async fn nothing_is_requested_without_a_username() {
    let server = MockServer::start().await;
    let config = Config::parse("", Path::new("test")).unwrap();
    let app = Sentri::with_store(config, Store::in_memory().await.unwrap(), true).unwrap();
    assert!(
        app.sync_open_source_with(&api(&app, &server), OssScope::Projects)
            .await
            .is_err()
    );
    assert!(!app.open_source_due(OssScope::Projects).await.unwrap());
    let view = app.open_source().await.unwrap();
    assert!(view.account.is_none() && view.repos.is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
}

fn trending(items: &[(&str, &str, &str)]) -> String {
    let items: Vec<String> = items
        .iter()
        .map(|(name, language, gained)| {
            format!(
                r#"{{"url": "https://github.com/{name}", "language": "{language}",
                "description": "A fast tool for the terminal that works with all of your files", "stars": "9,000", "addStars": "{gained}"}}"#
            )
        })
        .collect();
    format!(
        r#"{{"pubDate": "{}", "items": [{}]}}"#,
        Utc::now().to_rfc2822(),
        items.join(",")
    )
}

async fn mount_trending(server: &MockServer) {
    let base = "/raw/isboyjc/github-trending-api/main/data";
    for (file, items) in [
        ("weekly/all", &[("a/hot", "Go", "7,764")][..]),
        ("monthly/all", &[("a/hot", "Go", "9,000")][..]),
        ("weekly/rust", &[("a/crab", "Rust", "120")][..]),
    ] {
        Mock::given(path(format!("{base}/{file}.json")))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_raw(trending(items).into_bytes(), "text/plain; charset=utf-8"),
            )
            .mount(server)
            .await;
    }
}

/// `me/radar`, a terminal application, so there is something to compare.
async fn seed_radar(app: &Sentri) {
    let now = Utc::now();
    let repo = Repo {
        id: 5,
        name: "radar".into(),
        full_name: "me/radar".into(),
        html_url: "https://github.com/me/radar".into(),
        language: Some("Rust".into()),
        topics: vec!["tui".into(), "ratatui".into()],
        pushed_at: Some(now),
        ..Repo::default()
    };
    app.store()
        .save_github_repos("me", std::slice::from_ref(&repo), now)
        .await
        .unwrap();
    let analysis = Analysis {
        analyzed_at: Some(now),
        languages: vec![("Rust".into(), 1000)],
        ..Analysis::default()
    };
    app.store()
        .save_github_analysis(5, &analysis, now)
        .await
        .unwrap();
}

fn search_result() -> String {
    format!(
        r#"{{"total_count": 1, "incomplete_results": false, "items": [
        {{"id": 77, "name": "monitor", "full_name": "a/monitor",
          "html_url": "https://github.com/a/monitor", "language": "Rust",
          "topics": ["tui", "ratatui"], "stargazers_count": 400, "pushed_at": "{}"}}]}}"#,
        days_ago(2)
    )
}

#[tokio::test]
async fn explore_reads_trending_and_similar_projects_then_works_offline() {
    use sentri_core::github::explore::{List, list};
    let server = MockServer::start().await;
    mount_trending(&server).await;
    Mock::given(path("/search/repositories"))
        .and(query_param("sort", "stars"))
        .respond_with(json(&search_result(), 9))
        .mount(&server)
        .await;
    // Following a trending project asks GitHub for its id, once.
    Mock::given(path("/repos/a/hot"))
        .respond_with(json(
            r#"{"id": 88, "name": "hot", "full_name": "a/hot",
                "html_url": "https://github.com/a/hot", "language": "Go"}"#,
            40,
        ))
        .expect(1)
        .mount(&server)
        .await;
    let app = app().await;
    seed_radar(&app).await;
    let api = api(&app, &server);
    assert!(app.open_source_due(OssScope::Explore).await.unwrap());
    let report = app
        .sync_open_source_with(&api, OssScope::Explore)
        .await
        .unwrap();
    assert_eq!(report.trending, 2);
    assert_eq!(report.similar_found, 1);
    assert!(report.searches >= 1);
    assert_eq!(
        report.failed,
        Vec::<String>::new(),
        "a missing language is empty"
    );
    assert!(!app.open_source_due(OssScope::Explore).await.unwrap());
    let asked = server.received_requests().await.unwrap();
    assert!(
        asked
            .iter()
            .all(|r| !r.headers.contains_key("authorization")),
        "no token is sent"
    );

    let view = app.open_source().await.unwrap();
    let names = |which| -> Vec<String> {
        list(&view.picks, which)
            .iter()
            .map(|p| p.repo.repo.full_name.clone())
            .collect()
    };
    assert_eq!(names(List::Week), ["a/hot", "a/crab"]);
    assert_eq!(names(List::Month), ["a/hot"]);
    assert_eq!(names(List::Similar), ["a/monitor"]);
    assert_eq!(names(List::ForYou), ["a/monitor", "a/crab"]);
    assert!(view.repos.is_empty(), "Open Source lists only yours");

    let hot = api
        .repo("a/hot", &sentri_sources::Validators::default())
        .await
        .unwrap()
        .value;
    app.track_repo(&hot, Some(Track::Ignored)).await.unwrap();
    let view = app.open_source().await.unwrap();
    assert!(view.picks.iter().all(|p| p.repo.repo.full_name != "a/hot"));
}

#[tokio::test]
async fn explore_keeps_the_last_lists_when_a_source_fails() {
    let server = MockServer::start().await;
    mount_trending(&server).await;
    Mock::given(path("/search/repositories"))
        .respond_with(json(&search_result(), 9))
        .mount(&server)
        .await;
    let app = app().await;
    seed_radar(&app).await;
    app.sync_open_source_with(&api(&app, &server), OssScope::Explore)
        .await
        .unwrap();
    // The publisher is gone; searches still answer.
    let server = MockServer::start().await;
    Mock::given(path("/search/repositories"))
        .respond_with(json(&search_result(), 9))
        .mount(&server)
        .await;
    assert!(
        app.sync_open_source_with(&api(&app, &server), OssScope::Explore)
            .await
            .is_err()
    );
    let view = app.open_source().await.unwrap();
    assert_eq!(view.picks.len(), 3);
    assert!(view.explore_sync.last_error.is_some());
}

#[tokio::test]
async fn explore_stops_before_spending_the_search_quota() {
    let server = MockServer::start().await;
    mount_trending(&server).await;
    // The mock quota renews far in the future: waiting makes no sense.
    Mock::given(path("/search/repositories"))
        .respond_with(json(&search_result(), 1))
        .expect(1)
        .mount(&server)
        .await;
    let app = app().await;
    seed_radar(&app).await;
    let api = api(&app, &server);
    for _ in 0..2 {
        let report = app
            .sync_open_source_with(&api, OssScope::Explore)
            .await
            .unwrap();
        assert_eq!(report.trending, 2, "trending costs no quota");
    }
    let view = app.open_source().await.unwrap();
    assert!(
        view.picks.iter().any(|p| p.similar.is_some()),
        "results of the previous searches are kept"
    );
}

#[tokio::test]
async fn the_open_source_view_shows_the_week_of_explore_in_the_same_order() {
    use sentri_core::{FeedQuery, FeedView, SortOrder};
    let server = MockServer::start().await;
    mount_trending(&server).await;
    Mock::given(path("/search/repositories"))
        .respond_with(json(&search_result(), 9))
        .mount(&server)
        .await;
    let config = Config::parse(
        "[profile]\nlanguage = \"spanish\"\n[github]\nusername = \"me\"\n[[sources]]\nname = \"week\"\nkind = \"github\"\n\
         target = \"trending\"\nquery = \"weekly\"\n",
        Path::new("test"),
    )
    .unwrap();
    let app = Sentri::with_store(config, Store::in_memory().await.unwrap(), true).unwrap();
    seed_radar(&app).await;
    app.sync_open_source_with(&api(&app, &server), OssScope::Explore)
        .await
        .unwrap();
    let query = FeedQuery {
        sort: SortOrder::Trending,
        ..FeedQuery::view(FeedView::OpenSource)
    };
    let week = |items: Vec<sentri_app::Ranked>| -> Vec<(String, Option<u64>)> {
        items
            .into_iter()
            .map(|r| (r.item.opportunity.title, r.stars_week))
            .collect()
    };
    let expected = [
        ("a/hot".to_owned(), Some(7_764)),
        ("a/crab".to_owned(), Some(120)),
    ];
    // Projects are described in English: the language to read does not hide them.
    let first = app.feed(&query).await.unwrap().remove(0).item.opportunity;
    assert_eq!(
        sentri_core::Language::detect(&first.title, first.summary.as_deref()),
        Some(sentri_core::Language::English)
    );
    assert_eq!(week(app.feed(&query).await.unwrap()), expected);
    // Collecting soon after reuses the lists instead of downloading them.
    let requests = server.received_requests().await.unwrap().len();
    let report = app.collect(Some("week")).await.remove(0);
    assert_eq!(report.result, Ok((2, 0)));
    assert_eq!(server.received_requests().await.unwrap().len(), requests);
    assert_eq!(week(app.feed(&query).await.unwrap()), expected);
}
