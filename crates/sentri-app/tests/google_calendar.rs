//! Google Calendar against a mock Google: authorization (loopback, state,
//! PKCE), incremental sync with 410 recovery, confirmed publishing that is
//! safe to repeat, conflicts, deletions and offline behavior. No real
//! account, calendar or network is used.

use std::path::Path;

use chrono::{Duration, Utc};
use sentri_app::secrets::{Secrets, Service, Token};
use sentri_app::{Config, Connection, NewEntry, Published, Sentri, SyncTrigger};
use sentri_core::calendar::{Field, Origin, SyncState};
use sentri_sources::google::Endpoints;
use sentri_storage::Store;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const EVENTS: &str = "/calendar/v3/calendars/primary/events";

fn endpoints(server: &MockServer) -> Endpoints {
    let base = Url::parse(&server.uri()).unwrap();
    Endpoints {
        authorize: base.join("/auth").unwrap(),
        token: base.join("/token").unwrap(),
        revoke: base.join("/revoke").unwrap(),
        calendar: base.join("/calendar/v3/").unwrap(),
    }
}

fn env(name: &str) -> Option<String> {
    (name == "SENTRI_GOOGLE_CLIENT_ID").then(|| "test.apps.googleusercontent.com".to_owned())
}

async fn app(server: &MockServer, secrets: Secrets) -> Sentri {
    let config = Config::parse(
        "[profile]\ntimezone = \"America/Lima\"\n[calendar]\nauto_sync_minutes = 30\n",
        Path::new("test"),
    )
    .unwrap();
    Sentri::with_store(config, Store::in_memory().await.unwrap(), true)
        .unwrap()
        .with_secrets(secrets)
        .with_google(endpoints(server), env)
}

/// An app already authorized: a refresh token in the (memory) keyring and
/// a token endpoint that exchanges it.
async fn connected(server: &MockServer) -> Sentri {
    let secrets = Secrets::memory();
    secrets
        .set_for(
            Service::GoogleCalendar,
            "default",
            &Token::long("1//refresh").unwrap(),
        )
        .await
        .unwrap();
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "ya29.access", "expires_in": 3599, "token_type": "Bearer"
        })))
        .mount(server)
        .await;
    app(server, secrets).await
}

fn event(id: &str, title: &str, etag: &str, days: i64) -> Value {
    let start = Utc::now() + Duration::days(days);
    json!({
        "id": id, "etag": etag, "status": "confirmed", "summary": title,
        "htmlLink": format!("https://www.google.com/calendar/event?eid={id}"),
        "start": {"dateTime": start.to_rfc3339(), "timeZone": "America/Lima"},
        "end": {"dateTime": (start + Duration::hours(1)).to_rfc3339(), "timeZone": "America/Lima"},
        "organizer": {"self": true}
    })
}

async fn entries(app: &Sentri) -> Vec<sentri_core::CalendarEntry> {
    app.calendar(
        Utc::now() - Duration::days(60),
        Utc::now() + Duration::days(400),
    )
    .await
    .unwrap()
    .entries
}

/// Plays the browser: follows the consent URL to the loopback redirect.
fn browser(query: &'static str) -> impl FnOnce(&Url) + Send {
    move |url: &Url| {
        let pairs: std::collections::HashMap<String, String> =
            url.query_pairs().into_owned().collect();
        let redirect = Url::parse(&pairs["redirect_uri"]).unwrap();
        let state = if query.contains("state=") {
            String::new()
        } else {
            format!("&state={}", pairs["state"])
        };
        let target = format!("/?{query}{state}");
        tokio::spawn(async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
                .await
                .unwrap();
            s.write_all(format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
                .await
                .unwrap();
            let mut out = Vec::new();
            let _ = s.read_to_end(&mut out).await;
        });
    }
}

#[tokio::test]
async fn connects_through_the_browser_and_keeps_tokens_out_of_storage() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .respond_with(|req: &Request| {
            let body = String::from_utf8_lossy(&req.body);
            assert!(body.contains("code=the-code") && body.contains("code_verifier="));
            ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "ya29.access", "expires_in": 3599,
                "refresh_token": "1//refresh-token",
                "scope": "https://www.googleapis.com/auth/calendar.events"
            }))
        })
        .mount(&server)
        .await;
    let secrets = Secrets::memory();
    let app = app(&server, secrets.clone()).await;
    assert_eq!(
        app.google_status().await.unwrap().connection,
        Connection::NotConnected
    );
    let mut opened = None;
    let open = browser("code=the-code");
    app.connect_google(|url| {
        opened = Some(url.clone());
        open(url);
    })
    .await
    .unwrap();
    let url = opened.unwrap();
    assert!(url.as_str().contains("code_challenge_method=S256"));
    assert!(url.as_str().contains("calendar.events") && !url.as_str().contains("gmail"));
    assert_eq!(
        secrets
            .get_for(Service::GoogleCalendar, "default", false)
            .await
            .unwrap()
            .unwrap()
            .expose(),
        "1//refresh-token"
    );
    assert!(app.google_status().await.unwrap().is_connected());
}

#[tokio::test]
async fn a_forged_redirect_saves_nothing() {
    let server = MockServer::start().await;
    let secrets = Secrets::memory();
    let app = app(&server, secrets.clone()).await;
    let err = app
        .connect_google(browser("code=stolen&state=forged"))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("did not match"), "{err}");
    assert!(
        secrets
            .get_for(Service::GoogleCalendar, "default", false)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        0,
        "no exchange"
    );
}

#[tokio::test]
async fn syncs_a_window_then_changes_and_recovers_from_410() {
    let server = MockServer::start().await;
    let app = connected(&server).await;
    // First sync: a window in two pages.
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param("pageToken", "p2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("b", "Review", "1", 3)], "nextSyncToken": "s1"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param("syncToken", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("a", "Standup (moved)", "2", 1), {"id": "b", "status": "cancelled"}],
            "nextSyncToken": "s2"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param("syncToken", "s2"))
        .respond_with(ResponseTemplate::new(410).set_body_json(json!({
            "error": {"errors": [{"reason": "fullSyncRequired"}]}
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param_is_missing("syncToken"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("a", "Standup", "1", 1)], "nextPageToken": "p2"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param_is_missing("syncToken"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("c", "New after 410", "1", 2)], "nextSyncToken": "s3"
        })))
        .mount(&server)
        .await;

    let first = app.sync_google(SyncTrigger::Manual).await.unwrap();
    assert!(first.full);
    assert_eq!((first.pages, first.applied.inserted), (2, 2));
    let list = entries(&app).await;
    assert!(list.iter().all(|e| e.origin == Origin::Google));
    assert_eq!(
        app.google_status()
            .await
            .unwrap()
            .sync
            .sync_token
            .as_deref(),
        Some("s1")
    );

    let changes = app.sync_google(SyncTrigger::Manual).await.unwrap();
    assert!(!changes.full);
    assert_eq!((changes.applied.updated, changes.applied.removed), (1, 1));
    let titles: Vec<String> = entries(&app).await.into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["Standup (moved)"]);

    // The token expired: a full sync replaces it; "a" is no longer listed.
    let recovered = app.sync_google(SyncTrigger::Manual).await.unwrap();
    assert!(recovered.full);
    let titles: Vec<String> = entries(&app).await.into_iter().map(|e| e.title).collect();
    assert_eq!(titles, ["New after 410"]);
    let status = app.google_status().await.unwrap();
    assert_eq!(status.sync.sync_token.as_deref(), Some("s3"));
    assert_eq!(status.sync.failures, 0);

    // Automatic syncs wait for the interval.
    let auto = app.sync_google(SyncTrigger::Auto).await.unwrap();
    assert_eq!(auto.not_run.as_deref(), Some("not due yet"));
}

#[tokio::test]
async fn offline_failures_back_off_and_keep_local_data() {
    let server = MockServer::start().await;
    let app = connected(&server).await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("a", "Standup", "1", 1)], "nextSyncToken": "s1"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(503).set_body_json(json!({"error": {}})))
        .mount(&server)
        .await;
    app.sync_google(SyncTrigger::Manual).await.unwrap();
    let err = app.sync_google(SyncTrigger::Manual).await.unwrap_err();
    assert!(err.to_string().contains("503"), "{err}");
    let status = app.google_status().await.unwrap();
    assert_eq!(status.sync.failures, 1);
    assert!(status.sync.backing_off(Utc::now()));
    assert_eq!(status.sync.sync_token.as_deref(), Some("s1"), "cursor kept");
    assert_eq!(entries(&app).await.len(), 1, "nothing deleted locally");
    assert!(
        app.sync_google(SyncTrigger::Auto)
            .await
            .unwrap()
            .not_run
            .is_some()
    );
}

#[tokio::test]
async fn not_connected_never_reaches_google() {
    let server = MockServer::start().await;
    let app = app(&server, Secrets::memory()).await;
    let err = app.sync_google(SyncTrigger::Manual).await.unwrap_err();
    assert!(err.to_string().contains("auth connect"), "{err}");
    assert_eq!(
        app.sync_google(SyncTrigger::Auto)
            .await
            .unwrap()
            .not_run
            .as_deref(),
        Some("not connected")
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 0);
}

fn local_entry() -> NewEntry {
    NewEntry {
        title: "Hackathon".into(),
        starts_at: Utc::now() + Duration::days(5),
        ends_at: Some(Utc::now() + Duration::days(5) + Duration::hours(3)),
        ..NewEntry::default()
    }
}

/// Answers an insert or update with the event it received, with `etag`.
fn echo(etag: &'static str) -> impl Fn(&Request) -> ResponseTemplate {
    move |req: &Request| {
        let mut body: Value = serde_json::from_slice(&req.body).unwrap();
        body["etag"] = json!(etag);
        body["status"] = json!("confirmed");
        body["organizer"] = json!({"self": true});
        if body["id"].is_null() {
            body["id"] = json!(req.url.path().rsplit('/').next().unwrap());
        }
        ResponseTemplate::new(200).set_body_json(body)
    }
}

#[tokio::test]
async fn publishing_is_explicit_idempotent_and_conditional() {
    let server = MockServer::start().await;
    let app = connected(&server).await;
    let entry = app.create_entry(&local_entry()).await.unwrap();
    // The first insert reaches Google but the answer is lost.
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .and(query_param("sendUpdates", "none"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    assert!(app.publish_entry(entry.id).await.is_err());
    let reserved = app.calendar_entry(entry.id).await.unwrap();
    let id = reserved.google.clone().unwrap().event_id;
    assert_eq!(reserved.sync_state, SyncState::Local, "not confirmed");

    // The retry uses the same id; Google says it exists: no duplicate.
    Mock::given(method("POST"))
        .and(path(EVENTS))
        .respond_with(
            ResponseTemplate::new(409)
                .set_body_json(json!({"error": {"errors": [{"reason": "duplicate"}]}})),
        )
        .mount(&server)
        .await;
    let mut existing = event(&id, "Hackathon", "\"1\"", 5);
    existing["start"] =
        json!({"dateTime": entry.starts_at.to_rfc3339(), "timeZone": "America/Lima"});
    existing["end"] =
        json!({"dateTime": entry.ends_at.unwrap().to_rfc3339(), "timeZone": "America/Lima"});
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(existing.clone()))
        .mount(&server)
        .await;
    let (published, outcome) = app.publish_entry(entry.id).await.unwrap();
    assert_eq!(outcome, Published::Created);
    assert_eq!(published.sync_state, SyncState::Synced);
    assert_eq!(published.google.unwrap().event_id, id, "same id");
    let posts = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "POST" && r.url.path() == EVENTS)
        .count();
    assert_eq!(posts, 2);
    assert_eq!(
        app.publish_entry(entry.id).await.unwrap().1,
        Published::AlreadySynced
    );

    // An edit stays local until published; the update is conditional.
    app.update_entry(
        entry.id,
        &NewEntry {
            title: "Hackathon (final)".into(),
            ..local_entry()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        app.calendar_entry(entry.id).await.unwrap().sync_state,
        SyncState::Modified
    );
    Mock::given(method("PUT"))
        .and(path(format!("{EVENTS}/{id}")))
        .and(header("if-match", "\"1\""))
        .respond_with(echo("\"2\""))
        .expect(1)
        .mount(&server)
        .await;
    let (updated, outcome) = app.publish_entry(entry.id).await.unwrap();
    assert_eq!(outcome, Published::Updated);
    assert_eq!(updated.title, "Hackathon (final)");
    assert_eq!(updated.sync_state, SyncState::Synced);
}

#[tokio::test]
async fn a_concurrent_google_change_becomes_a_conflict_not_an_overwrite() {
    let server = MockServer::start().await;
    let app = connected(&server).await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("e1", "Standup", "\"1\"", 1)], "nextSyncToken": "s1"
        })))
        .mount(&server)
        .await;
    app.sync_google(SyncTrigger::Manual).await.unwrap();
    let entry = entries(&app).await.remove(0);
    app.update_entry(
        entry.id,
        &NewEntry {
            title: "Standup (mine)".into(),
            location: Some("Room 4".into()),
            starts_at: entry.starts_at,
            ends_at: entry.ends_at,
            time_zone: entry.time_zone.clone(),
            ..NewEntry::default()
        },
    )
    .await
    .unwrap();
    // Meanwhile someone renamed it in Google.
    let mut theirs = event("e1", "Standup (Google)", "\"2\"", 1);
    theirs["start"] = json!({"dateTime": entry.starts_at.to_rfc3339(), "timeZone": "America/Lima"});
    theirs["end"] =
        json!({"dateTime": entry.ends_at.unwrap().to_rfc3339(), "timeZone": "America/Lima"});
    Mock::given(method("GET"))
        .and(path(format!("{EVENTS}/e1")))
        .respond_with(ResponseTemplate::new(200).set_body_json(theirs))
        .mount(&server)
        .await;
    let err = app.publish_entry(entry.id).await.unwrap_err();
    assert!(err.to_string().contains("conflict"), "{err}");
    assert!(
        !server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .any(|r| r.method.as_str() == "PUT"),
        "nothing overwritten"
    );
    let mine = app.calendar_entry(entry.id).await.unwrap();
    assert_eq!(mine.sync_state, SyncState::Conflict);
    assert_eq!(mine.title, "Standup (mine)", "local version kept");
    let conflict = app.entry_conflict(entry.id).await.unwrap().unwrap();
    assert_eq!(conflict.remote.title, "Standup (Google)");

    // Take Google's title, keep my location: still waits for a publish.
    let resolved = app
        .resolve_conflict(entry.id, &[Field::Title])
        .await
        .unwrap();
    assert_eq!(resolved.title, "Standup (Google)");
    assert_eq!(resolved.location.as_deref(), Some("Room 4"));
    assert_eq!(resolved.sync_state, SyncState::Modified);
}

#[tokio::test]
async fn deleting_here_never_deletes_in_google() {
    let server = MockServer::start().await;
    let app = connected(&server).await;
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("e1", "Keep in Google", "\"1\"", 1), event("e2", "Delete everywhere", "\"7\"", 2)],
            "nextSyncToken": "s1"
        })))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    // Later, Google reports e2 deleted and e1 unchanged.
    Mock::given(method("GET"))
        .and(path(EVENTS))
        .and(query_param("syncToken", "s1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "items": [event("e1", "Keep in Google", "\"1\"", 1), {"id": "e2", "status": "cancelled"}],
            "nextSyncToken": "s2"
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .and(path(format!("{EVENTS}/e2")))
        .and(header("if-match", "\"7\""))
        .and(query_param("sendUpdates", "none"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    app.sync_google(SyncTrigger::Manual).await.unwrap();
    let list = entries(&app).await;
    app.delete_entry(list[0].id).await.unwrap();
    app.delete_entry_in_google(list[1].id).await.unwrap();
    assert_eq!(entries(&app).await.len(), 0);
    let deletes: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.method.as_str() == "DELETE")
        .map(|r| r.url.path().to_owned())
        .collect();
    assert_eq!(deletes, [format!("{EVENTS}/e2")], "only the one you chose");
    // The event deleted here is not brought back by the next sync.
    app.sync_google(SyncTrigger::Manual).await.unwrap();
    assert_eq!(entries(&app).await.len(), 0);
}

#[tokio::test]
async fn disconnecting_revokes_and_forgets_the_authorization() {
    let server = MockServer::start().await;
    let secrets = Secrets::memory();
    secrets
        .set_for(
            Service::GoogleCalendar,
            "default",
            &Token::long("1//refresh").unwrap(),
        )
        .await
        .unwrap();
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let app = app(&server, secrets.clone()).await;
    assert!(app.disconnect_google(true).await.unwrap());
    assert_eq!(
        app.google_status().await.unwrap().connection,
        Connection::NotConnected
    );
    let revoke = &server.received_requests().await.unwrap()[0];
    assert!(String::from_utf8_lossy(&revoke.body).contains("token="));
    assert!(
        !revoke.url.as_str().contains("refresh"),
        "token not in the URL"
    );
}
