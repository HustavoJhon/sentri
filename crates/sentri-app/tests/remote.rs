//! Global remote jobs: Remotive collection against a local mock server.
//!
//! The mock serves the same shape as `remotive.com/api/remote-jobs`, so
//! parsing, request limits, deduplication, error isolation and the
//! geographic filters and ranking are exercised without network access.

use std::path::Path;
use std::time::Duration;

use sentri_app::{Config, Sentri};
use sentri_core::{FeedQuery, FeedView, Modality, Region, SourceKind};
use sentri_storage::Store;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const JOBS: &str = r#"{
  "0-legal-notice": "Please link back to the URL found on Remotive AND mention Remotive as a source.",
  "job-count": 3,
  "jobs": [
    {
      "id": 101,
      "url": "https://remotive.com/remote-jobs/software-development/rust-backend-101",
      "title": "Rust Backend Engineer",
      "company_name": "Acme",
      "category": "Software Development",
      "tags": ["rust", "backend"],
      "job_type": "full_time",
      "publication_date": "2026-11-27T09:00:00",
      "candidate_required_location": "Americas, LATAM",
      "salary": "$60k - $80k",
      "description": "<p>Rust and Postgres.</p>"
    },
    {
      "id": 102,
      "url": "https://remotive.com/remote-jobs/software-development/go-engineer-102",
      "title": "Go Engineer",
      "company_name": "Beta",
      "category": "Software Development",
      "tags": ["go"],
      "job_type": "full_time",
      "publication_date": "2026-11-26T09:00:00",
      "candidate_required_location": "USA",
      "salary": "",
      "description": "<p>Go services.</p>"
    },
    {
      "id": 103,
      "url": "https://remotive.com/remote-jobs/software-development/developer-anywhere-103",
      "title": "Developer (anywhere)",
      "company_name": "Gamma",
      "category": "Software Development",
      "tags": [],
      "job_type": "contract",
      "publication_date": "2026-11-25T09:00:00",
      "candidate_required_location": "Worldwide",
      "salary": "",
      "description": ""
    }
  ]
}"#;

fn config(server: &MockServer, extra: &str) -> Config {
    let text = format!(
        r#"
[profile]
home_city = "Cusco"
country_code = "PE"

[http]
timeout_secs = 1

[[sources]]
name = "remotive"
kind = "remotive"
url = "{0}/api/remote-jobs"
target = "software-development"
{extra}
"#,
        server.uri()
    );
    Config::parse(&text, Path::new("test")).unwrap()
}

fn json(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.as_bytes().to_vec(), "application/json")
}

async fn app(server: &MockServer, extra: &str) -> Sentri {
    let store = Store::in_memory().await.unwrap();
    Sentri::with_store(config(server, extra), store, true).unwrap()
}

fn titles(feed: &[sentri_app::Ranked]) -> Vec<&str> {
    feed.iter()
        .map(|r| r.item.opportunity.title.as_str())
        .collect()
}

#[tokio::test]
async fn collects_remote_jobs_once_per_allowed_interval() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/remote-jobs"))
        .and(query_param("category", "software-development"))
        .respond_with(json(JOBS))
        .expect(1)
        .mount(&server)
        .await;
    let app = app(&server, "").await;

    let reports = app.collect(None).await;
    assert_eq!(reports[0].result, Ok((3, 3)));

    // A forced refresh right away is refused without a request: Remotive
    // asks for at most four requests a day.
    let again = app.collect(Some("remotive")).await;
    assert_eq!(again[0].result, Ok((0, 0)));
    let note = again[0].note.as_deref().unwrap();
    assert!(note.contains("one request every 6 h"), "{note}");

    let feed = app.feed(&FeedQuery::view(FeedView::Jobs)).await.unwrap();
    assert_eq!(feed.len(), 3, "stored results keep being shown");
    let rust = &feed
        .iter()
        .find(|r| r.item.opportunity.title == "Rust Backend Engineer")
        .unwrap()
        .item
        .opportunity;
    assert_eq!(rust.source, SourceKind::Remotive);
    assert_eq!(rust.modality, Modality::Online);
    assert_eq!(rust.work_from, ["Americas", "LATAM"]);
    assert_eq!(
        rust.salary
            .as_ref()
            .and_then(sentri_core::Salary::label)
            .as_deref(),
        Some("USD 60,000–80,000")
    );
    assert!(rust.original_url.starts_with("https://remotive.com/"));
    // The mock server verifies `expect(1)` when dropped.
}

#[tokio::test]
async fn ranks_and_filters_by_who_may_apply() {
    let server = MockServer::start().await;
    Mock::given(path("/api/remote-jobs"))
        .respond_with(json(JOBS))
        .mount(&server)
        .await;
    let app = app(&server, "").await;
    app.collect(None).await;

    let feed = app.feed(&FeedQuery::view(FeedView::Jobs)).await.unwrap();
    assert_eq!(
        titles(&feed).last(),
        Some(&"Go Engineer"),
        "USA-only ranks last for someone in Peru, but is still shown"
    );
    let go = feed.last().unwrap();
    assert!(
        go.relevance
            .reasons
            .iter()
            .any(|r| r.text == "Only open to USA")
    );

    let open = FeedQuery {
        open_to_country: true,
        ..FeedQuery::view(FeedView::Jobs)
    };
    let mut open_titles = titles(&app.feed(&open).await.unwrap())
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
    open_titles.sort();
    assert_eq!(
        open_titles,
        ["Developer (anywhere)", "Rust Backend Engineer"]
    );

    let north_america = FeedQuery {
        regions: vec![Region::NorthAmerica],
        ..FeedQuery::view(FeedView::Jobs)
    };
    assert_eq!(app.feed(&north_america).await.unwrap().len(), 3);

    let europe = FeedQuery {
        regions: vec![Region::Europe],
        ..FeedQuery::view(FeedView::Jobs)
    };
    assert_eq!(
        titles(&app.feed(&europe).await.unwrap()),
        ["Developer (anywhere)"]
    );
}

#[tokio::test]
async fn the_same_job_from_two_sources_is_stored_once() {
    let server = MockServer::start().await;
    Mock::given(path("/api/remote-jobs"))
        .respond_with(json(JOBS))
        .mount(&server)
        .await;
    let extra = format!(
        "[[sources]]\nname = \"remotive-rust\"\nkind = \"remotive\"\nurl = \"{}/api/remote-jobs\"\nquery = \"rust\"",
        server.uri()
    );
    let app = app(&server, &extra).await;
    let reports = app.collect(None).await;
    assert_eq!(reports[0].result, Ok((3, 3)));
    assert_eq!(reports[1].result, Ok((3, 0)), "every job merges by URL");
    let feed = app.feed(&FeedQuery::view(FeedView::Jobs)).await.unwrap();
    assert_eq!(feed.len(), 3);
    let sightings = app.store().sightings(feed[0].item.id).await.unwrap();
    assert_eq!(sightings.len(), 2);
}

#[tokio::test]
async fn errors_and_timeouts_are_isolated_per_source() {
    let server = MockServer::start().await;
    Mock::given(path("/slow/api/remote-jobs"))
        .respond_with(json(JOBS).set_delay(Duration::from_secs(5)))
        .mount(&server)
        .await;
    Mock::given(path("/broken/api/remote-jobs"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    Mock::given(path("/empty/api/remote-jobs"))
        .respond_with(json(r#"{"job-count": 0, "jobs": []}"#))
        .mount(&server)
        .await;
    Mock::given(path("/api/remote-jobs"))
        .respond_with(json(JOBS))
        .mount(&server)
        .await;
    let extra = format!(
        "[[sources]]\nname = \"slow\"\nkind = \"remotive\"\nurl = \"{0}/slow/api/remote-jobs\"\n\
         [[sources]]\nname = \"broken\"\nkind = \"remotive\"\nurl = \"{0}/broken/api/remote-jobs\"\n\
         [[sources]]\nname = \"empty\"\nkind = \"remotive\"\nurl = \"{0}/empty/api/remote-jobs\"",
        server.uri()
    );
    let app = app(&server, &extra).await;
    let reports = app.collect(None).await;
    let by_name = |name: &str| reports.iter().find(|r| r.source == name).unwrap();
    assert_eq!(by_name("remotive").result, Ok((3, 3)));
    let slow = by_name("slow").result.clone().unwrap_err();
    assert!(
        slow.starts_with("request failed") || slow.contains("timed out"),
        "a slow source fails on its own: {slow}"
    );
    let broken = by_name("broken").result.clone().unwrap_err();
    assert!(broken.contains("500"), "{broken}");
    assert_eq!(by_name("empty").result, Ok((0, 0)));

    let state = app.store().source_state("broken").await.unwrap();
    assert_eq!(state.consecutive_failures, 1);
    assert!(state.last_error.is_some());

    // A failed request counts against the limit too: no burst of retries.
    let retry = app.collect(Some("broken")).await;
    assert!(
        retry[0]
            .note
            .as_deref()
            .unwrap()
            .contains("one request every")
    );
}
