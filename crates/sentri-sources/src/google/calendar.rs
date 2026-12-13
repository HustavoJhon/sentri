//! Google Calendar API v3: the few calls SENTRI uses.
//!
//! Writes never notify guests (`sendUpdates=none`) and updates/deletes are
//! conditional on the version (`If-Match` etag) SENTRI last saw, so a
//! change made in Google meanwhile is never overwritten.

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use url::Url;

use super::{GoogleError, Secret, event, json as read_json};
use sentri_core::calendar::EventFields;
use sentri_core::calendar_sync::RemoteEvent;

/// Events per page (Google's default; the maximum is 2500).
pub const PAGE_SIZE: u32 = 250;

/// Which events to list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listing {
    /// A full sync of a window (the first sync, or after a 410).
    Window {
        time_min: DateTime<Utc>,
        time_max: DateTime<Utc>,
    },
    /// Changes since the last sync.
    Since(String),
}

/// One page of `events.list`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EventsPage {
    pub events: Vec<RemoteEvent>,
    /// Items Google sent that could not be read (skipped).
    pub skipped: usize,
    pub next_page_token: Option<String>,
    /// Only on the last page.
    pub next_sync_token: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CalendarApi {
    http: reqwest::Client,
    base: Url,
}

impl CalendarApi {
    pub const fn new(http: reqwest::Client, base: Url) -> Self {
        Self { http, base }
    }

    fn url(&self, calendar_id: &str, event_id: Option<&str>) -> Result<Url, GoogleError> {
        let mut url = self.base.clone();
        {
            let mut path = url
                .path_segments_mut()
                .map_err(|()| GoogleError::Invalid("bad Calendar API base".into()))?;
            path.pop_if_empty()
                .push("calendars")
                .push(calendar_id)
                .push("events");
            if let Some(id) = event_id {
                path.push(id);
            }
        }
        Ok(url)
    }

    /// One page of events. With [`Listing::Since`], Google answers
    /// [`GoogleError::Gone`] when the token expired.
    pub async fn list(
        &self,
        access: &Secret,
        calendar_id: &str,
        listing: &Listing,
        page_token: Option<&str>,
    ) -> Result<EventsPage, GoogleError> {
        let mut url = self.url(calendar_id, None)?;
        {
            let mut q = url.query_pairs_mut();
            // The same parameters on every request of a sync, as Google asks;
            // recurring events arrive as their instances.
            q.append_pair("singleEvents", "true")
                .append_pair("showDeleted", "true")
                .append_pair("maxResults", &PAGE_SIZE.to_string());
            match listing {
                Listing::Window { time_min, time_max } => {
                    q.append_pair("timeMin", &time_min.to_rfc3339())
                        .append_pair("timeMax", &time_max.to_rfc3339());
                }
                Listing::Since(token) => {
                    q.append_pair("syncToken", token);
                }
            }
            if let Some(page) = page_token {
                q.append_pair("pageToken", page);
            }
        }
        let body = read_json(
            self.http
                .get(url)
                .bearer_auth(access.expose())
                .send()
                .await?,
        )
        .await?;
        let mut page = EventsPage {
            next_page_token: body["nextPageToken"].as_str().map(str::to_owned),
            next_sync_token: body["nextSyncToken"].as_str().map(str::to_owned),
            ..EventsPage::default()
        };
        for item in body["items"].as_array().into_iter().flatten() {
            match event::parse(calendar_id, item) {
                Ok(e) => page.events.push(e),
                Err(e) => {
                    tracing::warn!(error = %e, "skipped an unreadable Google event");
                    page.skipped += 1;
                }
            }
        }
        Ok(page)
    }

    async fn get_raw(
        &self,
        access: &Secret,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<Value, GoogleError> {
        let url = self.url(calendar_id, Some(event_id))?;
        read_json(
            self.http
                .get(url)
                .bearer_auth(access.expose())
                .send()
                .await?,
        )
        .await
    }

    /// The current version of one event.
    pub async fn get(
        &self,
        access: &Secret,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<RemoteEvent, GoogleError> {
        event::parse(
            calendar_id,
            &self.get_raw(access, calendar_id, event_id).await?,
        )
    }

    /// Creates an event with the id SENTRI chose. Repeating it answers
    /// [`GoogleError::Duplicate`] instead of creating a second event.
    pub async fn insert(
        &self,
        access: &Secret,
        calendar_id: &str,
        event_id: &str,
        fields: &EventFields,
        default_zone: &str,
        source: Option<(&str, &Url)>,
    ) -> Result<RemoteEvent, GoogleError> {
        let mut body = json!({ "id": event_id });
        event::write_fields(&mut body, fields, default_zone)?;
        if let Some((title, url)) = source.filter(|(_, u)| matches!(u.scheme(), "http" | "https")) {
            body["source"] = json!({ "title": title, "url": url.as_str() });
        }
        let mut url = self.url(calendar_id, None)?;
        url.query_pairs_mut().append_pair("sendUpdates", "none");
        let answer = read_json(
            self.http
                .post(url)
                .bearer_auth(access.expose())
                .json(&body)
                .send()
                .await?,
        )
        .await?;
        event::parse(calendar_id, &answer)
    }

    /// Replaces the editable fields of an event, only if it is still the
    /// version `etag`. Everything else (attendees, reminders…) is kept.
    pub async fn update(
        &self,
        access: &Secret,
        calendar_id: &str,
        event_id: &str,
        etag: Option<&str>,
        fields: &EventFields,
        default_zone: &str,
    ) -> Result<RemoteEvent, GoogleError> {
        let mut current = self.get_raw(access, calendar_id, event_id).await?;
        if current["status"].as_str() == Some("cancelled") {
            return Err(GoogleError::NotFound);
        }
        let current_etag = current["etag"].as_str().map(str::to_owned);
        if etag.is_some() && current_etag.as_deref() != etag {
            return Err(GoogleError::PreconditionFailed);
        }
        event::write_fields(&mut current, fields, default_zone)?;
        let mut url = self.url(calendar_id, Some(event_id))?;
        url.query_pairs_mut().append_pair("sendUpdates", "none");
        let mut request = self
            .http
            .put(url)
            .bearer_auth(access.expose())
            .json(&current);
        if let Some(tag) = &current_etag {
            request = request.header(reqwest::header::IF_MATCH, tag);
        }
        let answer = read_json(request.send().await?).await?;
        event::parse(calendar_id, &answer)
    }

    /// Deletes an event, only if it is still the version `etag`. An event
    /// already deleted counts as deleted.
    pub async fn delete(
        &self,
        access: &Secret,
        calendar_id: &str,
        event_id: &str,
        etag: Option<&str>,
    ) -> Result<(), GoogleError> {
        let mut url = self.url(calendar_id, Some(event_id))?;
        url.query_pairs_mut().append_pair("sendUpdates", "none");
        let mut request = self.http.delete(url).bearer_auth(access.expose());
        if let Some(tag) = etag {
            request = request.header(reqwest::header::IF_MATCH, tag);
        }
        match read_json(request.send().await?).await {
            Ok(_) | Err(GoogleError::Gone) => Ok(()),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    fn api(server: &MockServer) -> CalendarApi {
        let base = Url::parse(&format!("{}/calendar/v3/", server.uri())).unwrap();
        CalendarApi::new(super::super::client().unwrap(), base)
    }

    fn token() -> Secret {
        Secret::new("ya29.test")
    }

    fn item(id: &str, title: &str, etag: &str) -> Value {
        json!({
            "id": id, "etag": etag, "status": "confirmed", "summary": title,
            "start": {"dateTime": "2026-12-20T18:00:00-05:00", "timeZone": "America/Lima"},
            "end": {"dateTime": "2026-12-20T19:00:00-05:00", "timeZone": "America/Lima"},
            "organizer": {"self": true}
        })
    }

    #[tokio::test]
    async fn lists_pages_of_a_window_then_by_sync_token() {
        let server = MockServer::start().await;
        let events = "/calendar/v3/calendars/primary/events";
        Mock::given(method("GET"))
            .and(path(events))
            .and(header("authorization", "Bearer ya29.test"))
            .and(query_param("singleEvents", "true"))
            .and(query_param("pageToken", "p2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [item("b", "B", "1"), {"id": "broken"}],
                "nextSyncToken": "sync-1"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(events))
            .and(query_param("syncToken", "sync-1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [{"id": "a", "status": "cancelled"}],
                "nextSyncToken": "sync-2"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(events))
            .and(query_param("syncToken", "old"))
            .respond_with(ResponseTemplate::new(410).set_body_json(json!({
                "error": {"errors": [{"reason": "fullSyncRequired"}], "code": 410}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(events))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "items": [item("a", "A", "1")], "nextPageToken": "p2"
            })))
            .mount(&server)
            .await;

        let api = api(&server);
        let now = Utc::now();
        let window = Listing::Window {
            time_min: now - Duration::days(30),
            time_max: now + Duration::days(365),
        };
        let first = api.list(&token(), "primary", &window, None).await.unwrap();
        assert_eq!(first.events.len(), 1);
        assert_eq!(first.next_page_token.as_deref(), Some("p2"));
        assert_eq!(first.next_sync_token, None, "only on the last page");
        let second = api
            .list(&token(), "primary", &window, Some("p2"))
            .await
            .unwrap();
        assert_eq!(second.events[0].id, "b");
        assert_eq!(
            second.skipped, 1,
            "an unreadable item does not fail the page"
        );
        assert_eq!(second.next_sync_token.as_deref(), Some("sync-1"));

        let changes = api
            .list(&token(), "primary", &Listing::Since("sync-1".into()), None)
            .await
            .unwrap();
        assert!(changes.events[0].cancelled);
        assert!(matches!(
            api.list(&token(), "primary", &Listing::Since("old".into()), None)
                .await,
            Err(GoogleError::Gone)
        ));

        let requests = server.received_requests().await.unwrap();
        let incremental = requests
            .iter()
            .find(|r| r.url.as_str().contains("syncToken=sync-1"))
            .unwrap();
        assert!(
            !incremental.url.as_str().contains("timeMin"),
            "Google rejects timeMin with a sync token"
        );
        assert!(
            requests.iter().all(|r| !r.url.as_str().contains("ya29")),
            "token never in URLs"
        );
    }

    #[tokio::test]
    async fn rate_limits_and_auth_errors_are_typed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/calendar/v3/calendars/primary/events/slow"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("retry-after", "30")
                    .set_body_json(json!({"error": {"errors": [{"reason": "rateLimitExceeded"}]}})),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/calendar/v3/calendars/primary/events/user"))
            .respond_with(
                ResponseTemplate::new(403).set_body_json(
                    json!({"error": {"errors": [{"reason": "userRateLimitExceeded"}]}}),
                ),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/calendar/v3/calendars/primary/events/auth"))
            .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": {}})))
            .mount(&server)
            .await;
        let api = api(&server);
        assert!(matches!(
            api.get(&token(), "primary", "slow").await,
            Err(GoogleError::RateLimited { retry_after: Some(d) }) if d.as_secs() == 30
        ));
        let user = api.get(&token(), "primary", "user").await.unwrap_err();
        assert!(matches!(user, GoogleError::RateLimited { .. }) && user.is_transient());
        assert!(matches!(
            api.get(&token(), "primary", "auth").await,
            Err(GoogleError::Unauthorized)
        ));
    }

    fn fields() -> EventFields {
        EventFields {
            title: "Hackathon".into(),
            starts_at: DateTime::parse_from_rfc3339("2026-12-20T15:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            ends_at: None,
            time_zone: Some("America/Lima".into()),
            ..EventFields::default()
        }
    }

    #[tokio::test]
    async fn inserts_with_our_id_without_notifying_guests() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/calendar/v3/calendars/primary/events"))
            .and(query_param("sendUpdates", "none"))
            .and(body_partial_json(json!({
                "id": "sentriabc", "summary": "Hackathon",
                "source": {"title": "SENTRI", "url": "https://devpost.example/h"}
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(item(
                "sentriabc",
                "Hackathon",
                "1",
            )))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/calendar/v3/calendars/primary/events"))
            .respond_with(
                ResponseTemplate::new(409)
                    .set_body_json(json!({"error": {"errors": [{"reason": "duplicate"}]}})),
            )
            .mount(&server)
            .await;
        let api = api(&server);
        let link = Url::parse("https://devpost.example/h").unwrap();
        let created = api
            .insert(
                &token(),
                "primary",
                "sentriabc",
                &fields(),
                "UTC",
                Some(("SENTRI", &link)),
            )
            .await
            .unwrap();
        assert_eq!(created.id, "sentriabc");
        assert!(matches!(
            api.insert(&token(), "primary", "sentriabc", &fields(), "UTC", None)
                .await,
            Err(GoogleError::Duplicate)
        ));
    }

    #[tokio::test]
    async fn updates_only_the_expected_version_and_keeps_other_fields() {
        let server = MockServer::start().await;
        let mut current = item("e1", "Old", "\"2\"");
        current["attendees"] = json!([{"email": "friend@example.com"}]);
        Mock::given(method("GET"))
            .and(path("/calendar/v3/calendars/primary/events/e1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(current))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/calendar/v3/calendars/primary/events/e1"))
            .and(header("if-match", "\"2\""))
            .and(query_param("sendUpdates", "none"))
            .respond_with(|req: &Request| {
                let mut body: Value = serde_json::from_slice(&req.body).unwrap();
                body["etag"] = json!("\"3\"");
                ResponseTemplate::new(200).set_body_json(body)
            })
            .expect(1)
            .mount(&server)
            .await;
        let api = api(&server);
        // Changed in Google since SENTRI read it: nothing is sent.
        assert!(matches!(
            api.update(&token(), "primary", "e1", Some("\"1\""), &fields(), "UTC")
                .await,
            Err(GoogleError::PreconditionFailed)
        ));
        let updated = api
            .update(&token(), "primary", "e1", Some("\"2\""), &fields(), "UTC")
            .await
            .unwrap();
        assert_eq!(updated.fields.title, "Hackathon");
        assert_eq!(updated.etag.as_deref(), Some("\"3\""));
        let put = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .find(|r| r.method.as_str() == "PUT")
            .unwrap();
        let sent: Value = serde_json::from_slice(&put.body).unwrap();
        assert_eq!(sent["attendees"][0]["email"], "friend@example.com");
    }

    #[tokio::test]
    async fn deletes_conditionally_and_accepts_already_deleted() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/calendar/v3/calendars/primary/events/e1"))
            .and(header("if-match", "\"2\""))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/calendar/v3/calendars/primary/events/e1"))
            .and(header("if-match", "\"1\""))
            .respond_with(ResponseTemplate::new(412).set_body_json(json!({"error": {}})))
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/calendar/v3/calendars/primary/events/gone"))
            .respond_with(
                ResponseTemplate::new(410)
                    .set_body_json(json!({"error": {"errors": [{"reason": "deleted"}]}})),
            )
            .mount(&server)
            .await;
        let api = api(&server);
        api.delete(&token(), "primary", "e1", Some("\"2\""))
            .await
            .unwrap();
        assert!(matches!(
            api.delete(&token(), "primary", "e1", Some("\"1\"")).await,
            Err(GoogleError::PreconditionFailed)
        ));
        api.delete(&token(), "primary", "gone", None).await.unwrap();
    }
}
