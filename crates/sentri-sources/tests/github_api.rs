//! The read-only GitHub client against a mock server: quotas, rate limits,
//! conditional requests, `202` statistics and where the token goes.

use std::time::Duration;

use sentri_sources::{FetchError, GitHubApi, HttpLimits, SafeClient, Validators, Visibility};
use wiremock::matchers::{header, header_exists, method, path, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

fn client() -> SafeClient {
    SafeClient::new(HttpLimits {
        timeout: Duration::from_secs(5),
        max_body_bytes: 100_000,
        max_redirects: 2,
        allow_private_networks: true,
    })
    .unwrap()
}

fn api(server: &MockServer, token: Option<&str>) -> GitHubApi {
    let base = format!("{}/", server.uri());
    GitHubApi::with_bases(
        client(),
        &base,
        &format!("{base}raw/"),
        token.map(str::to_owned),
    )
    .unwrap()
}

fn json(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_raw(body.as_bytes().to_vec(), "application/json; charset=utf-8")
        .insert_header("x-ratelimit-limit", "60")
        .insert_header("x-ratelimit-remaining", "57")
        .insert_header("x-ratelimit-reset", "1800000000")
}

const REPOS: &str = r#"[
  {"id": 1, "name": "sentri", "full_name": "me/sentri", "html_url": "https://github.com/me/sentri",
   "owner": {"login": "Me"}, "default_branch": "main", "pushed_at": "2026-12-01T00:00:00Z"},
  {"id": 2, "name": "theirs", "full_name": "org/theirs", "html_url": "https://github.com/org/theirs",
   "owner": {"login": "org"}}
]"#;

#[tokio::test]
async fn listing_reports_quota_validators_and_only_owned_repositories() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/users/me/repos"))
        .and(query_param("type", "owner"))
        .and(query_param("per_page", "100"))
        .and(header("x-github-api-version", "2022-11-28"))
        .respond_with(json(REPOS).insert_header("etag", "W/\"v1\""))
        .mount(&server)
        .await;
    let answer = api(&server, None)
        .repos_page("me", Visibility::Public, 1, &Validators::default())
        .await
        .unwrap();
    let names: Vec<&str> = answer.value.iter().map(|r| r.full_name.as_str()).collect();
    assert_eq!(
        names,
        ["me/sentri"],
        "another owner's repository is dropped"
    );
    assert_eq!(answer.validators.etag.as_deref(), Some("W/\"v1\""));
    let quota = answer.rate_limit.unwrap();
    assert_eq!((quota.limit, quota.remaining), (60, 57));
    assert_eq!(quota.reset.timestamp(), 1_800_000_000);
    let requests = server.received_requests().await.unwrap();
    let accept = requests[0].headers["accept"].to_str().unwrap();
    assert!(
        accept.starts_with("application/vnd.github+json"),
        "{accept}"
    );
    assert!(
        requests
            .iter()
            .all(|r| !r.headers.contains_key("authorization")),
        "no token configured, none sent"
    );
}

#[tokio::test]
async fn conditional_requests_answer_not_modified() {
    let server = MockServer::start().await;
    Mock::given(path("/users/me/repos"))
        .and(header("if-none-match", "W/\"v1\""))
        .and(header("authorization", "Bearer secret-token"))
        .respond_with(ResponseTemplate::new(304))
        .mount(&server)
        .await;
    let validators = Validators {
        etag: Some("W/\"v1\"".into()),
        last_modified: None,
    };
    let result = api(&server, Some("secret-token"))
        .repos_page("me", Visibility::Public, 1, &validators)
        .await;
    assert!(matches!(result, Err(FetchError::NotModified)));
}

#[tokio::test]
async fn rate_limits_say_when_to_retry() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/a/languages"))
        .respond_with(
            ResponseTemplate::new(403)
                .insert_header("x-ratelimit-limit", "60")
                .insert_header("x-ratelimit-remaining", "0")
                .insert_header("x-ratelimit-reset", "1800000000"),
        )
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/b/languages"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "60"))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/c/languages"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&server)
        .await;
    let gh = api(&server, None);
    match gh.languages("me/a").await {
        Err(FetchError::RateLimited {
            retry_at: Some(t), ..
        }) => {
            assert_eq!(t.timestamp(), 1_800_000_000);
        }
        other => panic!("expected a primary rate limit, got {other:?}"),
    }
    match gh.languages("me/b").await {
        Err(FetchError::RateLimited {
            retry_at: Some(t), ..
        }) => {
            let wait = (t - chrono::Utc::now()).num_seconds();
            assert!((50..=60).contains(&wait), "{wait}");
        }
        other => panic!("expected a secondary rate limit, got {other:?}"),
    }
    assert!(
        matches!(gh.languages("me/c").await, Err(FetchError::Status(403))),
        "a plain 403 (no permission) is not a rate limit"
    );
}

#[tokio::test]
async fn analysis_endpoints_parse_and_statistics_may_be_pending() {
    let server = MockServer::start().await;
    Mock::given(path("/repos/me/a/languages"))
        .respond_with(json(r#"{"Shell": 10, "Rust": 900}"#))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/a/git/trees/feat%2Fx"))
        .and(query_param("recursive", "1"))
        .respond_with(json(
            r#"{"truncated": true, "tree": [
                {"path": "Cargo.toml", "type": "blob"}, {"path": "src", "type": "tree"},
                {"path": "src/main.rs", "type": "blob"}]}"#,
        ))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/a/releases"))
        .and(query_param("per_page", "5"))
        .respond_with(json(
            r#"[{"tag_name": "v2", "draft": true}, {"tag_name": "v1", "name": "One",
                 "published_at": "2026-06-01T00:00:00Z", "prerelease": false}]"#,
        ))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/a/pulls"))
        .and(query_param("state", "open"))
        .respond_with(json(r#"[{"id": 1}, {"id": 2}]"#))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/a/stats/participation"))
        .respond_with(ResponseTemplate::new(202).set_body_raw("{}", "application/json"))
        .mount(&server)
        .await;
    Mock::given(path("/repos/me/b/stats/participation"))
        .respond_with(json(r#"{"all": [1, 2, 3], "owner": [1, 0, 0]}"#))
        .mount(&server)
        .await;
    let gh = api(&server, None);
    assert_eq!(
        gh.languages("me/a").await.unwrap().value,
        [("Rust".to_owned(), 900), ("Shell".to_owned(), 10)]
    );
    let (paths, truncated) = gh.tree("me/a", "feat/x").await.unwrap().value;
    assert_eq!(paths, ["Cargo.toml", "src/main.rs"]);
    assert!(truncated);
    let releases = gh.releases("me/a").await.unwrap().value;
    assert_eq!(releases.len(), 1, "drafts are not releases");
    assert_eq!(releases[0].tag, "v1");
    assert_eq!(gh.open_pulls("me/a").await.unwrap().value, 2);
    assert_eq!(
        gh.participation("me/a").await.unwrap().value,
        None,
        "202: still computing"
    );
    assert_eq!(
        gh.participation("me/b").await.unwrap().value,
        Some(vec![1, 2, 3])
    );
}

#[tokio::test]
async fn raw_files_carry_the_token_only_for_private_repositories() {
    let server = MockServer::start().await;
    Mock::given(path("/raw/me/a/main/web/package.json"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("{}", "text/plain; charset=utf-8"))
        .mount(&server)
        .await;
    Mock::given(path("/raw/me/a/main/big.txt"))
        .respond_with(ResponseTemplate::new(200).set_body_raw("x".repeat(500), "text/plain"))
        .mount(&server)
        .await;
    let gh = api(&server, Some("secret-token"));
    let public = gh
        .raw_file("me/a", "main", "web/package.json", false, 1000)
        .await
        .unwrap();
    assert_eq!(public.as_deref(), Some("{}"));
    gh.raw_file("me/a", "main", "web/package.json", true, 1000)
        .await
        .unwrap();
    assert_eq!(
        gh.raw_file("me/a", "main", "big.txt", false, 100)
            .await
            .unwrap(),
        None
    );
    let sent: Vec<bool> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r: &Request| r.headers.contains_key("authorization"))
        .collect();
    assert_eq!(sent, [false, true, false]);
}

#[tokio::test]
async fn private_listing_needs_a_token() {
    let server = MockServer::start().await;
    Mock::given(path("/user/repos"))
        .and(header_exists("authorization"))
        .and(query_param("visibility", "all"))
        .respond_with(json(REPOS))
        .mount(&server)
        .await;
    let without = api(&server, None)
        .repos_page("me", Visibility::IncludePrivate, 1, &Validators::default())
        .await;
    assert!(matches!(without, Err(FetchError::Forbidden(_))));
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        0,
        "nothing sent"
    );
    let with = api(&server, Some("t"))
        .repos_page("me", Visibility::IncludePrivate, 1, &Validators::default())
        .await
        .unwrap();
    assert_eq!(with.value.len(), 1);
}

#[tokio::test]
async fn debug_output_never_contains_the_token() {
    let server = MockServer::start().await;
    let shown = format!("{:?}", api(&server, Some("ghp_secretsecretsecret")));
    assert!(!shown.contains("ghp_"), "{shown}");
    assert!(shown.contains("<redacted>"));
    let anonymous = format!("{:?}", api(&server, None));
    assert!(anonymous.contains("token: None"), "{anonymous}");
}
