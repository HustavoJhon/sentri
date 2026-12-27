//! Platzi events connector.
//!
//! `platzi.com/eventos` is the public agenda of Platzi: live classes, talks
//! and conferences. Its `robots.txt` allows the page (only `/api/` and
//! private areas are closed) and there is no public feed, but the page
//! carries the whole agenda as JSON for its own interface: strings pushed
//! by inline scripts that, once joined, hold an `"events":[…]` list. One
//! request per run reads it. If the format changes the source fails with an
//! explanation instead of guessing.

use chrono::{DateTime, Duration, Utc};
use sentri_core::{CanonicalUrl, Category, Cost, Modality, Opportunity, SourceKind, classify};
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::SafeClient;
use crate::connector::{SourceError, SourceSpec};

pub const DEFAULT_AGENDA: &str = "https://platzi.com/eventos/";

#[derive(Debug, Clone)]
pub struct Platzi {
    pub(crate) spec: SourceSpec,
    agenda: Url,
    /// Leave out events that need a subscription (`target = "free"`).
    free_only: bool,
}

impl Platzi {
    pub fn new(spec: SourceSpec) -> Result<Self, SourceError> {
        let agenda = Url::parse(
            spec.url
                .as_deref()
                .map(str::trim)
                .filter(|url| !url.is_empty())
                .unwrap_or(DEFAULT_AGENDA),
        )
        .map_err(|e| SourceError::Config(format!("{}: {e}", spec.name)))?;
        if !matches!(agenda.host_str(), Some("platzi.com" | "www.platzi.com")) {
            return Err(SourceError::Config(format!(
                "{}: url must be the Platzi agenda, {DEFAULT_AGENDA}",
                spec.name
            )));
        }
        let free_only = match spec.target.as_deref().map(str::trim) {
            None | Some("" | "all") => false,
            Some("free") => true,
            Some(other) => {
                return Err(SourceError::Config(format!(
                    "{}: target must be free or all, not {other:?}",
                    spec.name
                )));
            }
        };
        Ok(Self {
            spec,
            agenda,
            free_only,
        })
    }

    pub async fn fetch(
        &self,
        http: &SafeClient,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, SourceError> {
        let page = http.get(&self.agenda).await?;
        let mut items = parse_agenda(&page.text(), &self.spec.name, now)?;
        if self.free_only {
            items.retain(|o| !matches!(o.cost, Cost::Paid(_)));
        }
        Ok(items)
    }
}

/// One event, with the fields SENTRI uses. Missing text arrives as the
/// string `"$undefined"`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    slug: String,
    title: String,
    #[serde(default)]
    about: Option<String>,
    starts_at: DateTime<Utc>,
    #[serde(default)]
    ends_at: Option<Value>,
    #[serde(default)]
    modality: Option<String>,
    #[serde(default)]
    place: Option<String>,
    #[serde(default)]
    city_label: Option<String>,
    /// `every_one` or `paid_users`.
    #[serde(default)]
    access_level: Option<String>,
    #[serde(default)]
    cover: Option<String>,
}

/// Upcoming events of the agenda, soonest first.
pub fn parse_agenda(
    html: &str,
    source_name: &str,
    now: DateTime<Utc>,
) -> Result<Vec<Opportunity>, SourceError> {
    let data = pushed_strings(html);
    let list = events_list(&data)
        .ok_or_else(|| SourceError::Parse("the Platzi agenda has no event list".into()))?;
    let total = list.len();
    let events: Vec<Event> = list
        .into_iter()
        .filter_map(|event| serde_json::from_value(event).ok())
        .collect();
    if events.is_empty() && total > 0 {
        return Err(SourceError::Parse(
            "the events of the Platzi agenda changed format".into(),
        ));
    }
    let mut items: Vec<Opportunity> = events
        .into_iter()
        .filter_map(|event| to_opportunity(event, source_name, now))
        .collect();
    items.sort_by_key(|o| o.dates.starts_at);
    Ok(items)
}

/// The strings inline scripts pass to `.push("…")`, decoded and joined: the
/// data is split among them at arbitrary points.
fn pushed_strings(html: &str) -> String {
    const PUSH: &str = ".push(";
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find(PUSH) {
        rest = &rest[at + PUSH.len()..];
        if !rest.starts_with('"') {
            continue;
        }
        let mut strings = serde_json::Deserializer::from_str(rest).into_iter::<String>();
        if let Some(Ok(text)) = strings.next() {
            out.push_str(&text);
            rest = &rest[strings.byte_offset()..];
        }
    }
    out
}

/// The first `"events":[…]` list whose elements are objects.
fn events_list(data: &str) -> Option<Vec<Value>> {
    const KEY: &str = "\"events\":";
    data.match_indices(KEY).find_map(|(at, _)| {
        let rest = &data[at + KEY.len()..];
        if !rest.starts_with('[') {
            return None;
        }
        serde_json::Deserializer::from_str(rest)
            .into_iter::<Vec<Value>>()
            .next()?
            .ok()
            .filter(|list| list.iter().all(Value::is_object))
    })
}

fn stated(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty() && !t.starts_with('$'))
}

fn to_opportunity(event: Event, source_name: &str, now: DateTime<Utc>) -> Option<Opportunity> {
    let ends_at = event
        .ends_at
        .as_ref()
        .and_then(Value::as_str)
        .and_then(|end| DateTime::parse_from_rfc3339(end).ok())
        .map(|end| end.to_utc());
    if ends_at.unwrap_or(event.starts_at + Duration::hours(3)) < now {
        return None;
    }
    let mut url = Url::parse(DEFAULT_AGENDA).ok()?;
    url.path_segments_mut()
        .ok()?
        .pop_if_empty()
        .extend([event.slug.as_str(), ""]);
    let canonical = CanonicalUrl::parse(url.as_str()).ok()?;
    let mut o = Opportunity::new(
        SourceKind::Platzi,
        source_name,
        url.as_str(),
        &canonical,
        &event.title,
        now,
    );
    o.external_id = Some(format!("platzi:{}", event.slug));
    // The title alone: descriptions mention courses and certificates.
    o.category = classify::category(&event.title).unwrap_or(Category::Event);
    o.summary = stated(event.about);
    o.image_url = stated(event.cover);
    o.dates.starts_at = Some(event.starts_at);
    o.dates.ends_at = ends_at;
    match event.modality.as_deref() {
        Some("virtual") => o.modality = Modality::Online,
        Some(other) => {
            o.modality = if other.starts_with('h') {
                Modality::Hybrid
            } else {
                Modality::InPerson
            };
            let mut place: Vec<String> = Vec::new();
            for part in [stated(event.place), stated(event.city_label)]
                .into_iter()
                .flatten()
            {
                if !place.contains(&part) {
                    place.push(part);
                }
            }
            o.location = (!place.is_empty()).then(|| place.join(", "));
        }
        None => {}
    }
    o.cost = match event.access_level.as_deref() {
        Some("every_one") => Cost::Free,
        Some("paid_users") => Cost::Paid(Some("Platzi subscription".into())),
        _ => Cost::Unknown,
    };
    o.author.name = Some("Platzi".into());
    o.tags = vec!["platzi".into()];
    Some(o)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-27T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    /// A page with `events`, its data split in two pushes like the real one.
    fn page(events: &str) -> String {
        let data = format!("5:{{\"messages\":{{\"events\":\"x\"}},\"events\":{events},\"n\":1}}");
        let mut middle = data.len() / 2;
        while !data.is_char_boundary(middle) {
            middle += 1;
        }
        let quoted = |s: &str| serde_json::to_string(s).unwrap();
        format!(
            "<script>a.push([1]);x.rsc.push({})</script><p>…</p><script>x.rsc.push({})</script>",
            quoted(&data[..middle]),
            quoted(&data[middle..])
        )
    }

    const EVENTS: &str = r#"[
      {"slug":"club-a1","title":"Platzi English | Discussion club","about":"Practica inglés\r\ncon \"todos\"",
       "startsAt":"2027-01-14T18:00:00-05:00","endsAt":"2027-01-14T19:00:00-05:00","modality":"virtual",
       "place":"Virtual","cityLabel":"$undefined","accessLevel":"paid_users","cover":"$undefined"},
      {"slug":"live261230","title":"Finanzas para 2027","startsAt":"2026-12-30T16:00:00-05:00",
       "endsAt":"$undefined","modality":"virtual","accessLevel":"every_one",
       "cover":"https://static.platzi.com/a.png"},
      {"slug":"conf","title":"Conferencia Platzi","startsAt":"2027-03-01T09:00:00-05:00",
       "modality":"presencial","place":"Ágora","cityLabel":"Bogotá"},
      {"slug":"old","title":"Pasado","startsAt":"2026-12-01T16:00:00-05:00"},
      {"slug":"broken"}]"#;

    #[test]
    fn reads_upcoming_events_with_their_time_and_access() {
        let items = parse_agenda(&page(EVENTS), "platzi-events", now()).unwrap();
        let titles: Vec<&str> = items.iter().map(|o| o.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Finanzas para 2027",
                "Platzi English | Discussion club",
                "Conferencia Platzi"
            ]
        );
        let live = &items[0];
        assert_eq!(live.original_url, "https://platzi.com/eventos/live261230/");
        assert_eq!(
            live.dates.starts_at.unwrap().to_rfc3339(),
            "2026-12-30T21:00:00+00:00"
        );
        assert_eq!((live.modality, &live.cost), (Modality::Online, &Cost::Free));
        assert_eq!((live.category, live.dates.ends_at), (Category::Event, None));
        assert!(matches!(items[1].cost, Cost::Paid(_)));
        assert_eq!(items[1].image_url, None);
        assert_eq!(items[2].modality, Modality::InPerson);
        assert_eq!(items[2].location.as_deref(), Some("Ágora, Bogotá"));
        assert_eq!(items[2].category, Category::Conference);
    }

    #[test]
    fn an_empty_agenda_is_fine_but_a_new_format_is_an_error() {
        assert_eq!(parse_agenda(&page("[]"), "p", now()).unwrap(), []);
        assert!(parse_agenda("<html></html>", "p", now()).is_err());
        assert!(parse_agenda(&page(r#"[{"name":"x"}]"#), "p", now()).is_err());
    }
}
