//! Google Calendar event JSON ↔ SENTRI's event model.
//!
//! All-day events use `date` (end exclusive) and stay all-day: they are
//! stored as midnight UTC of their dates, never turned into hours. Timed
//! events keep their instant and their IANA `timeZone`.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sentri_core::calendar::EventFields;
use sentri_core::calendar_sync::RemoteEvent;
use sentri_core::dates;
use sentri_core::text::{clean_block_opt, clean_opt};
use serde_json::{Value, json};

use super::GoogleError;

/// One end of an event: `(instant, all day, zone)`.
fn when(v: &Value) -> Option<(DateTime<Utc>, bool, Option<String>)> {
    let zone = v["timeZone"]
        .as_str()
        .filter(|z| sentri_core::zone::parse(z).is_ok())
        .map(str::to_owned);
    if let Some(date) = v["date"].as_str() {
        let d = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        return Some((dates::all_day(d), true, zone));
    }
    let at = DateTime::parse_from_rfc3339(v["dateTime"].as_str()?).ok()?;
    Some((at.with_timezone(&Utc), false, zone))
}

const MAX_LINE: usize = 2_048;
const MAX_DESCRIPTION: usize = 16_384;

fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Converts one item of `events.list` (or the answer of get/insert/update).
pub fn parse(calendar_id: &str, v: &Value) -> Result<RemoteEvent, GoogleError> {
    let id = v["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| GoogleError::Invalid("event without id".into()))?;
    let status = v["status"].as_str().map(str::to_owned);
    let cancelled = status.as_deref() == Some("cancelled");
    let fields = match when(&v["start"]) {
        Some((starts_at, all_day, zone)) => {
            let end = if v["endTimeUnspecified"].as_bool() == Some(true) {
                None
            } else {
                when(&v["end"]).map(|e| e.0)
            };
            EventFields {
                // Shown in a terminal: control and bidi characters go. The
                // limits are above Google's own, so nothing is cut.
                title: clean_opt(v["summary"].as_str(), MAX_LINE).unwrap_or_default(),
                description: clean_block_opt(v["description"].as_str(), MAX_DESCRIPTION),
                location: clean_opt(v["location"].as_str(), MAX_LINE),
                starts_at,
                ends_at: end.filter(|e| *e >= starts_at),
                all_day,
                time_zone: if all_day { None } else { zone },
            }
        }
        // Deleted events only guarantee their id.
        None if cancelled => EventFields::default(),
        None => return Err(GoogleError::Invalid(format!("event {id} has no start"))),
    };
    // Google sends `organizer.self` only when it is true.
    let organizer_is_me =
        v["organizer"].is_null() || v["organizer"]["self"].as_bool() == Some(true);
    let normal = matches!(v["eventType"].as_str(), None | Some("default"));
    let private_copy = v["privateCopy"].as_bool() == Some(true);
    Ok(RemoteEvent {
        calendar_id: calendar_id.to_owned(),
        id: id.to_owned(),
        cancelled,
        status,
        fields,
        etag: text(&v["etag"]),
        updated: v["updated"]
            .as_str()
            .and_then(|u| DateTime::parse_from_rfc3339(u).ok())
            .map(|u| u.with_timezone(&Utc)),
        html_link: text(&v["htmlLink"]).filter(|l| l.starts_with("https://")),
        recurring_event_id: text(&v["recurringEventId"]),
        // Invitations, birthdays, out-of-office… are shown, never edited.
        editable: organizer_is_me && normal && !private_copy,
    })
}

fn end_of(fields: &EventFields) -> DateTime<Utc> {
    match (fields.ends_at, fields.all_day) {
        (Some(end), true) if end > fields.starts_at => end,
        // A one-day all-day event: the next day, exclusive.
        (_, true) => fields.starts_at + Duration::days(1),
        (Some(end), false) => end,
        (None, false) => fields.starts_at,
    }
}

/// `start`/`end` objects for Google. Timed events need a zone: the event's
/// own, or `default_zone` (the system zone).
fn time_json(
    at: DateTime<Utc>,
    fields: &EventFields,
    default_zone: &str,
) -> Result<Value, GoogleError> {
    if fields.all_day {
        return Ok(json!({ "date": at.date_naive().format("%Y-%m-%d").to_string() }));
    }
    let zone = fields.time_zone.as_deref().unwrap_or(default_zone);
    let local =
        sentri_core::zone::rfc3339_in(at, zone).map_err(|e| GoogleError::Invalid(e.to_string()))?;
    Ok(json!({ "dateTime": local, "timeZone": zone }))
}

/// Writes the editable fields into `body` (a new event, or the full event
/// read from Google, so fields SENTRI does not edit — attendees, reminders,
/// colors — are kept).
pub fn write_fields(
    body: &mut Value,
    fields: &EventFields,
    default_zone: &str,
) -> Result<(), GoogleError> {
    if !body.is_object() {
        *body = json!({});
    }
    body["summary"] = json!(fields.title);
    body["description"] = fields
        .description
        .as_ref()
        .map_or(Value::Null, |d| json!(d));
    body["location"] = fields.location.as_ref().map_or(Value::Null, |l| json!(l));
    body["start"] = time_json(fields.starts_at, fields, default_zone)?;
    body["end"] = time_json(end_of(fields), fields, default_zone)?;
    body["endTimeUnspecified"] = json!(!fields.all_day && fields.ends_at.is_none());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn parses_timed_events_with_their_zone() {
        let v = json!({
            "id": "abc", "status": "confirmed", "etag": "\"3\"",
            "summary": "Rust\u{1b}[31m meetup", "location": "Lima", "description": "Talks\u{202e}",
            "htmlLink": "https://www.google.com/calendar/event?eid=abc",
            "updated": "2026-12-01T10:00:00.000Z",
            "start": {"dateTime": "2026-12-20T18:00:00-05:00", "timeZone": "America/Lima"},
            "end": {"dateTime": "2026-12-20T20:00:00-05:00", "timeZone": "America/Lima"},
            "organizer": {"email": "me@example.com", "self": true}
        });
        let e = parse("primary", &v).unwrap();
        assert_eq!(e.fields.starts_at.to_rfc3339(), "2026-12-20T23:00:00+00:00");
        assert_eq!(
            e.fields.ends_at.unwrap().to_rfc3339(),
            "2026-12-21T01:00:00+00:00"
        );
        assert_eq!(e.fields.time_zone.as_deref(), Some("America/Lima"));
        assert!(!e.fields.all_day && e.editable && !e.cancelled);
        assert!(!e.fields.title.contains('\u{1b}'), "no escape sequences");
        assert_eq!(e.fields.description.as_deref(), Some("Talks"));
        assert_eq!(e.etag.as_deref(), Some("\"3\""));
    }

    #[test]
    fn all_day_events_stay_all_day_with_an_exclusive_end() {
        let v = json!({
            "id": "trip", "summary": "Trip",
            "start": {"date": "2026-12-24"}, "end": {"date": "2026-12-27"}
        });
        let e = parse("primary", &v).unwrap();
        assert!(e.fields.all_day);
        assert_eq!(e.fields.starts_at, dates::all_day(d(2026, 12, 24)));
        assert_eq!(e.fields.ends_at, Some(dates::all_day(d(2026, 12, 27))));
        assert_eq!(e.fields.time_zone, None);

        // And back: the same dates, no hours.
        let mut body = json!({});
        write_fields(&mut body, &e.fields, "UTC").unwrap();
        assert_eq!(body["start"], json!({"date": "2026-12-24"}));
        assert_eq!(body["end"], json!({"date": "2026-12-27"}));

        // A one-day all-day entry without an end ends the next day.
        let single = EventFields {
            ends_at: None,
            ..e.fields
        };
        write_fields(&mut body, &single, "UTC").unwrap();
        assert_eq!(body["end"], json!({"date": "2026-12-25"}));
    }

    #[test]
    fn invitations_recurring_and_deleted_events() {
        let invite = json!({
            "id": "inv", "summary": "Team sync",
            "start": {"dateTime": "2026-12-21T09:00:00Z"}, "end": {"dateTime": "2026-12-21T09:30:00Z"},
            "organizer": {"email": "boss@example.com"}, "recurringEventId": "series1"
        });
        let e = parse("primary", &invite).unwrap();
        assert!(!e.editable, "organized by someone else");
        assert_eq!(e.recurring_event_id.as_deref(), Some("series1"));

        let birthday = json!({"id": "b", "eventType": "birthday", "start": {"date": "2026-05-01"}});
        assert!(!parse("primary", &birthday).unwrap().editable);

        let gone = json!({"id": "x", "status": "cancelled"});
        assert!(parse("primary", &gone).unwrap().cancelled);
        assert!(parse("primary", &json!({"id": "y"})).is_err(), "no start");
        assert!(parse("primary", &json!({"summary": "no id"})).is_err());
    }

    #[test]
    fn writes_timed_events_in_their_zone_and_keeps_other_fields() {
        let fields = EventFields {
            title: "Deadline review".into(),
            starts_at: sentri_core::zone::instant(
                d(2026, 7, 15),
                chrono::NaiveTime::from_hms_opt(10, 0, 0).unwrap(),
                "Europe/Madrid",
            )
            .unwrap(),
            ends_at: None,
            time_zone: Some("Europe/Madrid".into()),
            ..EventFields::default()
        };
        let mut body = json!({"attendees": [{"email": "a@example.com"}], "colorId": "5"});
        write_fields(&mut body, &fields, "America/Lima").unwrap();
        assert_eq!(
            body["start"],
            json!({"dateTime": "2026-07-15T10:00:00+02:00", "timeZone": "Europe/Madrid"})
        );
        assert_eq!(body["end"], body["start"], "no invented end time");
        assert_eq!(body["endTimeUnspecified"], json!(true));
        assert_eq!(body["colorId"], "5", "kept");
        assert_eq!(body["attendees"][0]["email"], "a@example.com", "kept");

        // Without its own zone, the system zone is used, not UTC.
        let local = EventFields {
            time_zone: None,
            ..fields
        };
        write_fields(&mut body, &local, "America/Lima").unwrap();
        assert_eq!(body["start"]["timeZone"], "America/Lima");
        assert_eq!(body["start"]["dateTime"], "2026-07-15T03:00:00-05:00");
    }
}
