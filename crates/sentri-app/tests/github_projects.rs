//! GitHub › My Projects sync against a mock GitHub: full and incremental
//! syncs, the quota budget, rate limits and offline reading. No real
//! account or network is used.

use std::path::Path;

use sentri_app::{Config, Sentri, SyncMode};
use sentri_core::github::{Activity, Confidence};
use sentri_sources::GitHubApi;
use sentri_storage::Store;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LISTING: &str = r#"[
  {"id": 10, "name": "shop-web", "full_name": "me/shop-web", "owner": {"login": "me"},
   "html_url": "https://github.com/me/shop-web", "default_branch": "main",
   "language": "TypeScript", "topics": ["shop"], "stargazers_count": 3,
   "created_at": "2026-01-01T00:00:00Z", "pushed_at": "2026-12-10T00:00:00Z"},
  {"id": 11, "name": "fork", "full_name": "me/fork", "owner": {"login": "me"}, "fork": true,
   "html_url": "https://github.com/me/fork", "default_branch": "main",
   "pushed_at": "2026-12-09T00:00:00Z"}
]"#;

async fn app() -> Sentri {
    let config = Config::parse(
        "[github]\nusername = \"me\"\nauto_sync = true\n",
        Path::new("test"),
    )
    .unwrap();
    let mut config = config;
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

async fn mount_analysis(server: &MockServer) {
    let routes = [
        (
            "/repos/me/shop-web/git/trees/main",
            r#"{"tree": [{"path": "package.json", "type": "blob"},
                {"path": "Dockerfile", "type": "blob"}], "truncated": false}"#,
        ),
        (
            "/repos/me/shop-web/languages",
            r#"{"TypeScript": 9000, "CSS": 1000}"#,
        ),
        ("/repos/me/shop-web/releases", "[]"),
        ("/repos/me/shop-web/pulls", r#"[{"id": 1}]"#),
    ];
    for (route, body) in routes {
        Mock::given(path(route))
            .respond_with(json(body, 50))
            .expect(1)
            .mount(server)
            .await;
    }
    Mock::given(path("/repos/me/shop-web/stats/participation"))
        .respond_with(ResponseTemplate::new(202).set_body_raw("{}", "application/json"))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(path("/raw/me/shop-web/main/package.json"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"dependencies": {"react": "19", "pg": "8"}}"#,
            "text/plain",
        ))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn full_sync_lists_analyzes_and_reads_back_offline() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/repos"))
        .respond_with(json(LISTING, 58).insert_header("etag", "W/\"list-1\""))
        .expect(1)
        .mount(&server)
        .await;
    mount_analysis(&server).await;
    let app = app().await;
    let report = app
        .sync_github_with(&api(&app, &server), SyncMode::Full)
        .await
        .unwrap();
    assert_eq!(report.listed, 2);
    assert_eq!(report.analyzed, 1, "the fork is listed but not analyzed");
    assert_eq!(report.pending, 0);
    drop(server); // Everything below reads SQLite only.

    let view = app.github_projects().await.unwrap();
    assert_eq!(view.account.as_deref(), Some("me"));
    assert_eq!(view.projects.len(), 2);
    assert!(view.sync.listed_at.is_some() && view.sync.analyzed_at.is_some());
    assert_eq!(view.sync.rate_remaining, Some(50));
    let web = view
        .projects
        .iter()
        .find(|p| p.repo.name == "shop-web")
        .unwrap();
    let analysis = web.analysis.as_ref().unwrap();
    assert_eq!(analysis.open_pulls, Some(1));
    assert_eq!(analysis.weekly_commits, None, "GitHub was still computing");
    let tech = |id: &str| analysis.technologies.iter().find(|d| d.id == id);
    assert_eq!(tech("react").unwrap().confidence, Confidence::Detected);
    assert_eq!(tech("docker").unwrap().confidence, Confidence::Detected);
    assert_eq!(tech("postgresql").unwrap().confidence, Confidence::Inferred);
    assert_eq!(view.stack.repos, 1, "forks are not part of the profile");
    assert_eq!(view.stack.languages[0].name, "TypeScript");
    assert_ne!(Activity::of(&web.repo, view.now), Activity::Archived);
    assert!(
        view.recommendations
            .iter()
            .any(|r| r.title == "Review 1 open pull request in shop-web")
    );
    // The listing also refreshed the ranking signals.
    let signals = app.cached_github_signals().unwrap();
    assert_eq!(signals.languages, ["typescript"]);
}

#[tokio::test]
async fn unchanged_listing_costs_no_analysis_requests() {
    let server = MockServer::start().await;
    let first = Mock::given(path("/users/me/repos"))
        .respond_with(json(LISTING, 58).insert_header("etag", "W/\"list-1\""))
        .expect(1)
        .mount_as_scoped(&server)
        .await;
    mount_analysis(&server).await;
    let app = app().await;
    let gh = api(&app, &server);
    app.sync_github_with(&gh, SyncMode::Full).await.unwrap();
    drop(first);

    // Same ETag: GitHub answers 304 and nothing changed, so nothing is
    // analyzed again (the analysis mocks above expect exactly one call).
    Mock::given(path("/users/me/repos"))
        .and(header("if-none-match", "W/\"list-1\""))
        .respond_with(ResponseTemplate::new(304))
        .expect(1)
        .mount(&server)
        .await;
    let report = app.sync_github_with(&gh, SyncMode::Full).await.unwrap();
    assert!(report.not_modified);
    assert_eq!(report.listed, 2);
    assert_eq!(report.analyzed, 0);
    assert_eq!(app.github_projects().await.unwrap().projects.len(), 2);
}

#[tokio::test]
async fn analysis_stops_before_spending_the_quota_reserve() {
    let server = MockServer::start().await;
    Mock::given(path("/users/me/repos"))
        .respond_with(json(LISTING, 12))
        .mount(&server)
        .await;
    let app = app().await;
    let report = app
        .sync_github_with(&api(&app, &server), SyncMode::Full)
        .await
        .unwrap();
    assert_eq!(report.analyzed, 0);
    assert_eq!(report.pending, 1);
    assert_eq!(report.stopped.as_deref(), Some("stopped to keep API quota"));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1, "only the listing was requested");
    let view = app.github_projects().await.unwrap();
    assert_eq!(view.pending(), 1);
    assert_eq!(view.sync.analyzed_at, None, "the analysis is not complete");
}

#[tokio::test]
async fn rate_limits_back_off_until_reset_and_data_stays_readable() {
    let server = MockServer::start().await;
    let ok = Mock::given(path("/users/me/repos"))
        .respond_with(json(LISTING, 58))
        .mount_as_scoped(&server)
        .await;
    let app = app().await;
    let gh = api(&app, &server);
    app.sync_github_with(&gh, SyncMode::ListOnly).await.unwrap();
    drop(ok);

    Mock::given(path("/users/me/repos"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-limit", "60")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", "1900000000"),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = app
        .sync_github_with(&gh, SyncMode::ListOnly)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("rate limited"), "{error}");
    let view = app.github_projects().await.unwrap();
    assert_eq!(view.projects.len(), 2, "last data still shown");
    assert_eq!(view.sync.consecutive_failures, 1);
    assert_eq!(
        view.sync.next_attempt_at.map(|t| t.timestamp()),
        Some(1_900_000_000),
        "waits for GitHub's reset"
    );
    assert!(
        !app.github_sync_due(chrono::Duration::hours(6))
            .await
            .unwrap(),
        "automatic syncs wait"
    );
    // A manual sync before the reset is refused without a request
    // (the 403 mock above expects exactly one call).
    let again = app.sync_github_with(&gh, SyncMode::Full).await.unwrap_err();
    assert!(again.to_string().contains("rate limited"), "{again}");
}

#[tokio::test]
async fn nothing_is_requested_without_a_username() {
    let server = MockServer::start().await;
    let config = Config::parse("", Path::new("test")).unwrap();
    let app = Sentri::with_store(config, Store::in_memory().await.unwrap(), true).unwrap();
    let view = app.github_projects().await.unwrap();
    assert_eq!(view.account, None);
    assert!(
        app.sync_github_with(&api(&app, &server), SyncMode::Full)
            .await
            .is_err()
    );
    assert!(
        !app.github_sync_due(chrono::Duration::hours(6))
            .await
            .unwrap()
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}
