//! Open Source and Contributions endpoints against a mock GitHub: star
//! pages with dates, conditional requests, repository activity, issue
//! search (pull requests and closed issues left out), the separate search
//! quota and token checks. No real account or network.

use std::time::Duration;

use chrono::{DateTime, Utc};
use sentri_sources::{FetchError, GitHubApi, HttpLimits, QuotaResource, SafeClient, Validators};
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn api(server: &MockServer, token: Option<&str>) -> GitHubApi {
    let client = SafeClient::new(HttpLimits {
        timeout: Duration::from_secs(5),
        max_body_bytes: 200_000,
        max_redirects: 2,
        allow_private_networks: true,
    })
    .unwrap();
    let base = format!("{}/", server.uri());
    GitHubApi::with_bases(
        client,
        &base,
        &format!("{base}raw/"),
        token.map(str::to_owned),
    )
    .unwrap()
}

fn json(body: &str, resource: &str, remaining: u32) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_raw(body.as_bytes().to_vec(), "application/json; charset=utf-8")
        .insert_header("x-ratelimit-limit", "60")
        .insert_header("x-ratelimit-remaining", remaining.to_string().as_str())
        .insert_header("x-ratelimit-reset", "1800000000")
        .insert_header("x-ratelimit-resource", resource)
        .insert_header("etag", "W/\"stars-v1\"")
}

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
        .unwrap()
        .to_utc()
}

const STARS: &str = r#"[
  {"starred_at": "2026-11-01T10:00:00Z", "repo": {"id": 10, "name": "axum", "full_name": "tokio-rs/axum",
   "html_url": "https://github.com/tokio-rs/axum", "language": "Rust", "topics": ["http", "tokio"],
   "stargazers_count": 20000, "pushed_at": "2026-12-10T00:00:00Z", "archived": false}},
  {"starred_at": "2026-10-01T10:00:00Z", "repo": {"id": 11, "name": "old", "full_name": "someone/old",
   "html_url": "https://github.com/someone/old", "archived": true, "pushed_at": "2022-01-01T00:00:00Z"}},
  {"starred_at": "2026-09-01T10:00:00Z", "repo": {"id": 12, "name": "mine", "full_name": "Me/mine",
   "html_url": "https://github.com/Me/mine"}},
  {"starred_at": "2026-09-01T10:00:00Z", "repo": {"id": 13, "name": "secret", "full_name": "org/secret",
   "html_url": "https://github.com/org/secret", "private": true}}
]"#;

#[tokio::test]
async fn star_pages_carry_dates_and_drop_own_and_private_repositories() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/starred"))
        .and(query_param("per_page", "100"))
        .and(query_param("page", "1"))
        .respond_with(json(STARS, "core", 41))
        .expect(1)
        .mount(&server)
        .await;
    let answer = api(&server, None)
        .starred_page("me", 1, &Validators::default())
        .await
        .unwrap();
    assert_eq!(answer.value.listed, 4, "GitHub's count, before filtering");
    let names: Vec<&str> = answer
        .value
        .stars
        .iter()
        .map(|s| s.repo.full_name.as_str())
        .collect();
    assert_eq!(names, ["tokio-rs/axum", "someone/old"]);
    assert_eq!(
        answer.value.stars[0].starred_at.unwrap().to_rfc3339(),
        "2026-11-01T10:00:00+00:00"
    );
    assert!(answer.value.stars[1].repo.archived, "archived flag kept");
    assert_eq!(answer.validators.etag.as_deref(), Some("W/\"stars-v1\""));
    assert_eq!(answer.rate_limit.unwrap().remaining, 41);
    let requests = server.received_requests().await.unwrap();
    let accept = requests[0].headers.get("accept").unwrap().to_str().unwrap();
    assert_eq!(accept, "application/vnd.github.star+json");
}

#[tokio::test]
async fn unchanged_star_pages_answer_not_modified() {
    let server = MockServer::start().await;
    Mock::given(path("/users/me/starred"))
        .and(header("if-none-match", "W/\"stars-v1\""))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    let validators = Validators {
        etag: Some("W/\"stars-v1\"".into()),
        last_modified: None,
    };
    let result = api(&server, None).starred_page("me", 2, &validators).await;
    assert!(matches!(result, Err(FetchError::NotModified)));
}

const RECENT: &str = r#"[
  {"number": 5, "created_at": "2026-12-01T00:00:00Z", "user": {"login": "ana"},
   "pull_request": {"merged_at": "2026-12-03T00:00:00Z"}},
  {"number": 4, "created_at": "2026-11-20T00:00:00Z", "closed_at": "2026-11-25T00:00:00Z", "user": {"login": "Bob"}},
  {"number": 3, "created_at": "2026-11-10T00:00:00Z", "user": {"login": "bob"}},
  {"number": 2, "created_at": "2025-01-01T00:00:00Z", "closed_at": "2026-12-01T00:00:00Z", "user": {"login": "old"}},
  {"number": 1, "created_at": "2025-01-01T00:00:00Z", "user": {"login": "x"},
   "pull_request": {"merged_at": null}}
]"#;

#[tokio::test]
async fn recent_activity_counts_issues_pulls_and_people() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/tokio-rs/axum/issues"))
        .and(query_param("state", "all"))
        .and(query_param("since", "2026-09-13T12:00:00Z"))
        .respond_with(json(RECENT, "core", 30))
        .mount(&server)
        .await;
    let recent = api(&server, None)
        .recent_activity("tokio-rs/axum", 90, now())
        .await
        .unwrap()
        .value;
    assert_eq!(recent.days, 90);
    assert_eq!((recent.issues_opened, recent.issues_closed), (2, 2));
    assert_eq!((recent.pulls_opened, recent.pulls_merged), (1, 1));
    assert_eq!(recent.people, 2, "ana and bob (case-insensitive)");
    assert!(!recent.capped);
}

const RELEASES: &str = r###"[
  {"tag_name": "v0.9.0", "name": "0.9", "draft": false, "prerelease": false,
   "published_at": "2026-12-01T00:00:00Z", "html_url": "https://github.com/tokio-rs/axum/releases/tag/v0.9.0",
   "body": "## Highlights\n\n* **New** router"},
  {"tag_name": "v1.0-draft", "draft": true},
  {"tag_name": "v0.9.0-rc1", "prerelease": true, "published_at": "2026-11-01T00:00:00Z", "html_url": "http://evil/x"}
]"###;

#[tokio::test]
async fn releases_keep_links_and_summaries_and_skip_drafts() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/tokio-rs/axum/releases"))
        .and(query_param("per_page", "10"))
        .respond_with(json(RELEASES, "core", 29))
        .mount(&server)
        .await;
    let releases = api(&server, None)
        .latest_releases("tokio-rs/axum", 10)
        .await
        .unwrap()
        .value;
    assert_eq!(releases.len(), 2);
    assert_eq!(
        releases[0].summary.as_deref(),
        Some("Highlights New router")
    );
    assert!(
        releases[0]
            .url
            .as_deref()
            .unwrap()
            .starts_with("https://github.com/")
    );
    assert!(releases[1].prerelease);
    assert_eq!(releases[1].url, None, "only https links");
}

const SEARCH: &str = r#"{"total_count": 3, "incomplete_results": true, "items": [
  {"id": 100, "number": 7, "title": "Document the router", "state": "open",
   "html_url": "https://github.com/tokio-rs/axum/issues/7", "comments": 2,
   "labels": [{"name": "good first issue"}, {"name": "A-docs"}], "assignees": [],
   "created_at": "2026-11-01T00:00:00Z", "updated_at": "2026-12-10T00:00:00Z",
   "body": "We need **docs** for `Router::nest`.\n\n<!-- template -->"},
  {"id": 101, "number": 8, "title": "A pull request", "state": "open",
   "html_url": "https://github.com/tokio-rs/axum/pull/8", "pull_request": {"url": "x"}},
  {"id": 102, "number": 9, "title": "Bad url", "state": "open", "html_url": "http://evil.example/x/y/issues/9"}
]}"#;

#[tokio::test]
async fn issue_search_uses_the_search_quota_and_leaves_pull_requests_out() {
    let server = MockServer::start().await;
    let query =
        "is:issue is:open no:assignee archived:false label:\"good first issue\" language:rust";
    Mock::given(path("/search/issues"))
        .and(query_param("q", query))
        .and(query_param("sort", "updated"))
        .and(query_param("per_page", "50"))
        .respond_with(json(SEARCH, "search", 8))
        .mount(&server)
        .await;
    let answer = api(&server, None)
        .search_issues(query, 50, &Validators::default())
        .await
        .unwrap();
    let page = answer.value;
    assert_eq!(page.total, 3);
    assert!(page.incomplete);
    assert_eq!(page.pulls_skipped, 1);
    assert_eq!(page.issues.len(), 1, "pull request and bad URL dropped");
    let issue = &page.issues[0];
    assert_eq!(issue.repo, "tokio-rs/axum");
    assert_eq!(issue.labels, ["good first issue", "A-docs"]);
    assert_eq!(
        issue.excerpt.as_deref(),
        Some("We need docs for Router::nest.")
    );
    assert!(issue.open);
    assert_eq!(issue.assignees, 0);
    let quota = answer.rate_limit.unwrap();
    assert_eq!(quota.resource, QuotaResource::Search);
    assert_eq!(quota.remaining, 8);
}

#[tokio::test]
async fn search_rate_limits_say_when_to_retry() {
    let server = MockServer::start().await;
    Mock::given(path("/search/issues"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", "1800000000")
                .insert_header("x-ratelimit-resource", "search"),
        )
        .mount(&server)
        .await;
    let error = api(&server, None)
        .search_issues("is:issue", 50, &Validators::default())
        .await
        .unwrap_err();
    let FetchError::RateLimited { retry_at, .. } = error else {
        panic!("expected a rate limit, got {error}");
    };
    assert_eq!(retry_at.unwrap().timestamp(), 1_800_000_000);
}

#[tokio::test]
async fn a_closed_issue_refresh_reports_its_state() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/tokio-rs/axum/issues/7"))
        .respond_with(json(
            r#"{"id": 100, "number": 7, "title": "Docs", "state": "closed",
                "html_url": "https://github.com/tokio-rs/axum/issues/7",
                "assignee": {"login": "someone"}}"#,
            "core",
            20,
        ))
        .mount(&server)
        .await;
    let issue = api(&server, None)
        .issue("tokio-rs/axum", 7, &Validators::default())
        .await
        .unwrap()
        .value
        .unwrap();
    assert!(!issue.open);
    assert_eq!(issue.assignees, 1);
}

#[tokio::test]
async fn token_checks_use_user_and_the_free_rate_limit_endpoint() {
    let server = MockServer::start().await;
    Mock::given(path("/user"))
        .and(header("authorization", "Bearer ghp_valid"))
        .respond_with(json(r#"{"login": "Me"}"#, "core", 4999))
        .mount(&server)
        .await;
    Mock::given(path("/rate_limit"))
        .respond_with(json(
            r#"{"resources": {"core": {"limit": 5000, "remaining": 4999, "reset": 1800000000},
                "search": {"limit": 30, "remaining": 30, "reset": 1800000060}}}"#,
            "core",
            4999,
        ))
        .mount(&server)
        .await;
    let api = api(&server, Some("ghp_valid"));
    assert_eq!(api.whoami().await.unwrap().value, "Me");
    let (core, search) = api.rate_limits().await.unwrap();
    assert_eq!(core.unwrap().limit, 5000);
    let search = search.unwrap();
    assert_eq!((search.limit, search.resource), (30, QuotaResource::Search));
    // The token went to the mock API host only, and never in the URL.
    let requests: Vec<Request> = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|r| !r.url.as_str().contains("ghp_")));
}
