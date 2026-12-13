//! Calendar use cases. Google Calendar sync is not connected yet (it needs
//! OAuth credentials, see docs/calendar.md); everything here is local.

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use sentri_core::calendar::{DateSource, EventDraft, sync_policy};
use sentri_core::{CalendarEntry, FeedItem, OpportunityId, SyncPolicy};
use sentri_storage::NewEntry;

use crate::{AppError, Sentri};

/// An event as typed in a form or on the command line: a date, optional
/// times and an optional IANA zone.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EventForm {
    pub kind: sentri_core::EntryKind,
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub date: Option<NaiveDate>,
    /// No start time: an all-day event.
    pub start: Option<NaiveTime>,
    pub end: Option<NaiveTime>,
    /// Last day, for events over several days or past midnight.
    pub end_date: Option<NaiveDate>,
    /// IANA zone of the times; `None` uses the local zone.
    pub zone: Option<String>,
}

impl EventForm {
    /// Parses `YYYY-MM-DD`.
    pub fn parse_date(text: &str) -> Result<NaiveDate, String> {
        NaiveDate::parse_from_str(text.trim(), "%Y-%m-%d")
            .map_err(|_| format!("{:?} is not a date like 2026-12-20", text.trim()))
    }

    /// Parses `HH:MM`.
    pub fn parse_time(text: &str) -> Result<NaiveTime, String> {
        NaiveTime::parse_from_str(text.trim(), "%H:%M")
            .map_err(|_| format!("{:?} is not a time like 18:30", text.trim()))
    }

    /// The entry to save. All-day events stay all-day (no hours are made
    /// up); times are read in the form's zone, or `local_zone`.
    pub fn to_entry(&self, local_zone: &str) -> Result<NewEntry, String> {
        let title = self.title.trim();
        if title.is_empty() {
            return Err("write a title".into());
        }
        let date = self.date.ok_or("enter a date: SENTRI does not guess one")?;
        if self.start.is_none() && self.end.is_some() {
            return Err("an end time needs a start time".into());
        }
        let zone = self
            .zone
            .as_deref()
            .map(str::trim)
            .filter(|z| !z.is_empty())
            .unwrap_or(local_zone);
        sentri_core::zone::parse(zone).map_err(|e| e.to_string())?;
        let last_day = self.end_date.unwrap_or(date);
        if last_day < date {
            return Err("the end date is before the start date".into());
        }
        let (starts_at, ends_at, all_day) = match self.start {
            None => (
                sentri_core::dates::all_day(date),
                // Exclusive end, as Google Calendar stores it.
                self.end_date
                    .map(|d| sentri_core::dates::all_day(d + Duration::days(1))),
                true,
            ),
            Some(start) => {
                let at = |d, t| sentri_core::zone::instant(d, t, zone).map_err(|e| e.to_string());
                let starts_at = at(date, start)?;
                let ends_at = match self.end {
                    Some(end) => Some(at(last_day, end)?),
                    None => None,
                };
                if ends_at.is_some_and(|e| e < starts_at) {
                    return Err(
                        "the end is before the start; for events past midnight set the end date"
                            .into(),
                    );
                }
                (starts_at, ends_at, false)
            }
        };
        Ok(NewEntry {
            kind: self.kind,
            title: title.to_owned(),
            starts_at,
            ends_at,
            all_day,
            notes: self.description.clone().filter(|d| !d.trim().is_empty()),
            location: self.location.clone().filter(|l| !l.trim().is_empty()),
            time_zone: (!all_day).then(|| zone.to_owned()),
        })
    }
}

/// What the calendar shows for a period.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalendarData {
    /// Entries in SENTRI's calendar.
    pub entries: Vec<CalendarEntry>,
    /// Dated opportunities in the period not yet added (suggestions).
    pub suggestions: Vec<FeedItem>,
}

/// State of the Google Calendar integration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoogleSync {
    /// No OAuth credentials configured: nothing is synchronized.
    NotConnected,
}

impl Sentri {
    pub async fn calendar(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<CalendarData, AppError> {
        let entries = self.store().entries_between(from, to).await?;
        let scheduled: std::collections::HashSet<i64> =
            entries.iter().filter_map(|e| e.opportunity_id).collect();
        let suggestions = self
            .store()
            .dated_between(from, to)
            .await?
            .into_iter()
            .filter(|i| !scheduled.contains(&i.id.0))
            .collect();
        Ok(CalendarData {
            entries,
            suggestions,
        })
    }

    /// Adds an opportunity's dates to SENTRI's calendar. This does not
    /// register or apply to anything.
    pub async fn schedule(&self, id: OpportunityId) -> Result<Vec<CalendarEntry>, AppError> {
        Ok(self.store().schedule_opportunity(id, Utc::now()).await?)
    }

    /// The event proposed for an opportunity, to review before saving.
    pub async fn opportunity_draft(&self, id: OpportunityId) -> Result<EventDraft, AppError> {
        Ok(sentri_core::calendar::draft_for(
            &self.store().get(id).await?.opportunity,
        ))
    }

    /// Saves the reviewed event of an opportunity in SENTRI's calendar
    /// (publishing it to Google is a separate, confirmed step).
    pub async fn add_opportunity_event(
        &self,
        id: OpportunityId,
        entry: &NewEntry,
        date_source: DateSource,
    ) -> Result<CalendarEntry, AppError> {
        Ok(self
            .store()
            .save_opportunity_entry(id, entry, date_source, Utc::now())
            .await?)
    }

    /// One entry (hidden ones are not found).
    pub async fn calendar_entry(&self, id: i64) -> Result<CalendarEntry, AppError> {
        Ok(self.store().calendar_entry(id).await?)
    }

    pub async fn create_entry(&self, new: &NewEntry) -> Result<CalendarEntry, AppError> {
        Ok(self.store().create_entry(new, Utc::now()).await?)
    }

    pub async fn update_entry(&self, id: i64, new: &NewEntry) -> Result<CalendarEntry, AppError> {
        Ok(self.store().update_entry(id, new, Utc::now()).await?)
    }

    pub async fn delete_entry(&self, id: i64) -> Result<(), AppError> {
        Ok(self.store().delete_entry(id).await?)
    }

    /// How an opportunity would sync once Google Calendar is connected.
    pub fn sync_policy(&self, item: &FeedItem) -> SyncPolicy {
        sync_policy(&item.opportunity, &self.config().profile)
    }

    pub const fn google_sync(&self) -> GoogleSync {
        GoogleSync::NotConnected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    fn form() -> EventForm {
        EventForm {
            title: "Meetup".into(),
            date: Some(d(2026, 12, 20)),
            ..EventForm::default()
        }
    }

    #[test]
    fn all_day_events_keep_dates_only() {
        let one = form().to_entry("America/Lima").unwrap();
        assert!(one.all_day);
        assert_eq!(one.starts_at, sentri_core::dates::all_day(d(2026, 12, 20)));
        assert_eq!((one.ends_at, one.time_zone), (None, None));
        let trip = EventForm {
            end_date: Some(d(2026, 12, 22)),
            ..form()
        }
        .to_entry("America/Lima")
        .unwrap();
        assert_eq!(
            trip.ends_at,
            Some(sentri_core::dates::all_day(d(2026, 12, 23)))
        );
    }

    #[test]
    fn times_use_the_given_zone_or_the_local_one() {
        let t = |s| EventForm::parse_time(s).unwrap();
        let lima = EventForm {
            start: Some(t("18:00")),
            end: Some(t("20:00")),
            ..form()
        }
        .to_entry("America/Lima")
        .unwrap();
        assert_eq!(lima.starts_at.to_rfc3339(), "2026-12-20T23:00:00+00:00");
        assert_eq!(lima.time_zone.as_deref(), Some("America/Lima"));
        let madrid = EventForm {
            start: Some(t("18:00")),
            zone: Some("Europe/Madrid".into()),
            ..form()
        }
        .to_entry("America/Lima")
        .unwrap();
        assert_eq!(madrid.starts_at.to_rfc3339(), "2026-12-20T17:00:00+00:00");
        assert_eq!(madrid.ends_at, None, "no invented end");
    }

    #[test]
    fn rejects_missing_dates_and_backwards_times() {
        let t = |s| EventForm::parse_time(s).unwrap();
        assert!(
            EventForm {
                date: None,
                ..form()
            }
            .to_entry("UTC")
            .unwrap_err()
            .contains("date")
        );
        let late = EventForm {
            start: Some(t("22:00")),
            end: Some(t("02:00")),
            ..form()
        };
        assert!(late.to_entry("UTC").is_err());
        let overnight = EventForm {
            end_date: Some(d(2026, 12, 21)),
            ..late
        }
        .to_entry("UTC")
        .unwrap();
        assert_eq!(
            (overnight.ends_at.unwrap() - overnight.starts_at).num_hours(),
            4
        );
        assert!(EventForm::parse_date("20/12/2026").is_err());
        assert!(
            EventForm {
                zone: Some("Mars/Base".into()),
                start: Some(t("10:00")),
                ..form()
            }
            .to_entry("UTC")
            .is_err()
        );
    }
}
