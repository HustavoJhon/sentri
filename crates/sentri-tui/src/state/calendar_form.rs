//! The event form: create or edit an entry, or review the event of an
//! opportunity before adding it. Dates and times are typed in a zone (the
//! local one by default); nothing is guessed, and sending to Google needs
//! a second, explicit `y`.

use chrono::{DateTime, Duration, Local, NaiveDate, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_app::{EventForm, NewEntry};
use sentri_core::calendar::{DateSource, EventDraft};
use sentri_core::{CalendarEntry, EntryKind, OpportunityId};

use crate::input::LineInput;

pub const LABELS: [&str; 8] = [
    "Title",
    "Date",
    "Start",
    "End",
    "End date",
    "Zone",
    "Location",
    "Description",
];
const TITLE: usize = 0;
const DATE: usize = 1;
const START: usize = 2;
const END: usize = 3;
const END_DATE: usize = 4;
const ZONE: usize = 5;
const LOCATION: usize = 6;
const DESCRIPTION: usize = 7;
/// The "also in Google Calendar" switch, after the text fields.
pub const GOOGLE: usize = LABELS.len();

/// What the form saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    New,
    Edit(i64),
    Opportunity(OpportunityId),
}

/// The source's own date, kept exactly while you do not change it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Published {
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    all_day: bool,
    /// Date and time fields as first shown.
    texts: [String; 4],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFormState {
    pub target: Target,
    pub kind: EntryKind,
    pub inputs: Vec<LineInput>,
    pub focus: usize,
    /// Also create (or update) it in Google Calendar.
    pub google: bool,
    /// Google Calendar is connected (the switch is offered).
    pub can_google: bool,
    /// Waiting for the `y` that sends it to Google.
    pub confirming: bool,
    pub error: Option<String>,
    /// Where the date comes from, shown under the fields.
    pub date_note: Option<String>,
    published: Option<Published>,
}

/// What a key did to the form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Open,
    Cancelled,
    Save {
        target: Target,
        entry: NewEntry,
        date_source: DateSource,
        publish: bool,
    },
}

/// Date and time texts of an instant: in `zone`, or local.
fn texts(
    starts_at: DateTime<Utc>,
    ends_at: Option<DateTime<Utc>>,
    all_day: bool,
    zone: Option<&str>,
) -> [String; 4] {
    if all_day {
        let last = ends_at
            .map(|e| (e - Duration::days(1)).date_naive())
            .filter(|last| *last > starts_at.date_naive());
        return [
            starts_at.date_naive().format("%Y-%m-%d").to_string(),
            String::new(),
            String::new(),
            last.map(|d| d.format("%Y-%m-%d").to_string())
                .unwrap_or_default(),
        ];
    }
    let wall = |t: DateTime<Utc>| {
        zone.and_then(|z| sentri_core::zone::wall_clock(t, z).ok())
            .unwrap_or_else(|| t.with_timezone(&Local).naive_local())
    };
    let start = wall(starts_at);
    let end = ends_at.map(wall);
    [
        start.format("%Y-%m-%d").to_string(),
        start.format("%H:%M").to_string(),
        end.map(|e| e.format("%H:%M").to_string())
            .unwrap_or_default(),
        end.filter(|e| e.date() != start.date())
            .map(|e| e.format("%Y-%m-%d").to_string())
            .unwrap_or_default(),
    ]
}

impl EventFormState {
    fn blank(target: Target, can_google: bool) -> Self {
        Self {
            target,
            kind: EntryKind::Personal,
            inputs: vec![LineInput::default(); LABELS.len()],
            focus: TITLE,
            google: false,
            can_google,
            confirming: false,
            error: None,
            date_note: None,
            published: None,
        }
    }

    fn set(&mut self, field: usize, value: &str) {
        self.inputs[field] = LineInput::with_value(value);
    }

    /// A new entry on `day` (the day you are on in the calendar).
    pub fn new_on(day: NaiveDate, can_google: bool) -> Self {
        let mut form = Self::blank(Target::New, can_google);
        form.set(DATE, &day.format("%Y-%m-%d").to_string());
        form
    }

    /// Editing an existing entry.
    pub fn edit(entry: &CalendarEntry, can_google: bool) -> Self {
        let mut form = Self::blank(Target::Edit(entry.id), can_google && entry.in_google());
        form.kind = entry.kind;
        form.set(TITLE, &entry.title);
        let [date, start, end, end_date] = texts(
            entry.starts_at,
            entry.ends_at,
            entry.all_day,
            entry.time_zone.as_deref(),
        );
        form.set(DATE, &date);
        form.set(START, &start);
        form.set(END, &end);
        form.set(END_DATE, &end_date);
        form.set(ZONE, entry.time_zone.as_deref().unwrap_or_default());
        form.set(LOCATION, entry.location.as_deref().unwrap_or_default());
        form.set(DESCRIPTION, &one_line(entry.notes.as_deref()));
        form
    }

    /// Reviewing the event proposed for an opportunity.
    pub fn opportunity(id: OpportunityId, draft: &EventDraft, can_google: bool) -> Self {
        let mut form = Self::blank(Target::Opportunity(id), can_google);
        form.kind = draft.kind;
        form.set(TITLE, &draft.title);
        form.set(LOCATION, draft.location.as_deref().unwrap_or_default());
        form.set(DESCRIPTION, &one_line(draft.description.as_deref()));
        if let Some(starts_at) = draft.starts_at {
            let shown = texts(starts_at, draft.ends_at, draft.all_day, None);
            for (field, text) in [DATE, START, END, END_DATE].into_iter().zip(&shown) {
                form.set(field, text);
            }
            form.published = Some(Published {
                starts_at,
                ends_at: draft.ends_at,
                all_day: draft.all_day,
                texts: shown,
            });
            form.date_note = Some(format!(
                "{}: date published by the source",
                draft.kind.label()
            ));
        } else {
            form.date_note =
                Some("No date published: enter one (it will be marked as entered by you)".into());
            form.focus = DATE;
        }
        form
    }

    fn value(&self, field: usize) -> String {
        self.inputs[field].value().trim().to_owned()
    }

    fn optional(&self, field: usize) -> Option<String> {
        Some(self.value(field)).filter(|v| !v.is_empty())
    }

    /// The entry, and whether its date is the source's or yours.
    fn build(&self, local_zone: Option<&str>) -> Result<(NewEntry, DateSource), String> {
        let current = [DATE, START, END, END_DATE].map(|f| self.value(f));
        if let Some(p) = self.published.as_ref().filter(|p| p.texts == current) {
            let title = self.value(TITLE);
            if title.is_empty() {
                return Err("write a title".into());
            }
            return Ok((
                NewEntry {
                    kind: self.kind,
                    title,
                    starts_at: p.starts_at,
                    ends_at: p.ends_at,
                    all_day: p.all_day,
                    notes: self.optional(DESCRIPTION),
                    location: self.optional(LOCATION),
                    time_zone: self.optional(ZONE),
                },
                DateSource::Confirmed,
            ));
        }
        let parse_date = |f| {
            self.optional(f)
                .map(|t| EventForm::parse_date(&t))
                .transpose()
        };
        let parse_time = |f| {
            self.optional(f)
                .map(|t| EventForm::parse_time(&t))
                .transpose()
        };
        let form = EventForm {
            kind: self.kind,
            title: self.value(TITLE),
            description: self.optional(DESCRIPTION),
            location: self.optional(LOCATION),
            date: parse_date(DATE)?,
            start: parse_time(START)?,
            end: parse_time(END)?,
            end_date: parse_date(END_DATE)?,
            zone: self.optional(ZONE),
        };
        let zone = match (form.zone.as_deref(), local_zone) {
            (Some(zone), _) | (None, Some(zone)) => zone.to_owned(),
            (None, None) if form.start.is_none() => "UTC".to_owned(),
            (None, None) => {
                return Err(
                    "unknown local time zone: fill Zone (e.g. America/Lima) or set [profile] timezone"
                        .into(),
                );
            }
        };
        Ok((form.to_entry(&zone)?, DateSource::User))
    }

    pub fn on_key(&mut self, key: KeyEvent, local_zone: Option<&str>) -> Outcome {
        if self.confirming {
            return match key.code {
                KeyCode::Char('y' | 'Y') => self.save(local_zone, true),
                KeyCode::Char('n' | 'N') => self.save(local_zone, false),
                _ => {
                    self.confirming = false;
                    Outcome::Open
                }
            };
        }
        let last = if self.can_google { GOOGLE } else { GOOGLE - 1 };
        match key.code {
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1).min(last),
            KeyCode::BackTab | KeyCode::Up => self.focus = self.focus.saturating_sub(1),
            KeyCode::Enter => {
                return match self.build(local_zone) {
                    Err(e) => {
                        self.error = Some(e);
                        Outcome::Open
                    }
                    Ok(_) if self.google => {
                        self.confirming = true;
                        Outcome::Open
                    }
                    Ok(_) => self.save(local_zone, false),
                };
            }
            KeyCode::Char(' ') if self.focus == GOOGLE => self.google = !self.google,
            _ if self.focus < GOOGLE => {
                self.inputs[self.focus].handle(key);
                self.error = None;
            }
            _ => {}
        }
        Outcome::Open
    }

    fn save(&mut self, local_zone: Option<&str>, publish: bool) -> Outcome {
        match self.build(local_zone) {
            Ok((entry, date_source)) => Outcome::Save {
                target: self.target.clone(),
                entry,
                date_source,
                publish,
            },
            Err(e) => {
                self.confirming = false;
                self.error = Some(e);
                Outcome::Open
            }
        }
    }
}

/// The description in one editable line (its first paragraph kept whole).
fn one_line(text: Option<&str>) -> String {
    text.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn typed(form: &mut EventFormState, text: &str) {
        for c in text.chars() {
            form.on_key(key(KeyCode::Char(c)), Some("America/Lima"));
        }
    }

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn creates_a_timed_event_in_the_local_zone() {
        let mut form = EventFormState::new_on(d(2026, 12, 20), false);
        typed(&mut form, "Rust meetup");
        form.on_key(key(KeyCode::Tab), None);
        form.on_key(key(KeyCode::Tab), None);
        typed(&mut form, "18:00");
        let Outcome::Save {
            entry,
            date_source,
            publish,
            ..
        } = form.on_key(key(KeyCode::Enter), Some("America/Lima"))
        else {
            panic!("saved");
        };
        assert_eq!(entry.starts_at.to_rfc3339(), "2026-12-20T23:00:00+00:00");
        assert_eq!(entry.time_zone.as_deref(), Some("America/Lima"));
        assert_eq!((date_source, publish), (DateSource::User, false));
    }

    #[test]
    fn google_needs_a_second_yes() {
        let mut form = EventFormState::new_on(d(2026, 12, 20), true);
        typed(&mut form, "Hackathon");
        form.focus = GOOGLE;
        form.on_key(key(KeyCode::Char(' ')), None);
        assert!(form.google);
        assert_eq!(form.on_key(key(KeyCode::Enter), Some("UTC")), Outcome::Open);
        assert!(form.confirming, "asks before Google");
        let Outcome::Save { publish, .. } = form.on_key(key(KeyCode::Char('n')), Some("UTC"))
        else {
            panic!("saved");
        };
        assert!(!publish, "n saves only in SENTRI");
        form.confirming = true;
        let Outcome::Save { publish, .. } = form.on_key(key(KeyCode::Char('y')), Some("UTC"))
        else {
            panic!("saved");
        };
        assert!(publish);
    }

    #[test]
    fn opportunity_dates_stay_confirmed_unless_you_change_them() {
        let starts_at = Utc::now() + Duration::days(10);
        let draft = EventDraft {
            kind: EntryKind::Event,
            title: "DevFest".into(),
            description: Some("Talks\n\nhttps://devfest.example/".into()),
            location: Some("Lima".into()),
            starts_at: Some(starts_at),
            ends_at: None,
            all_day: false,
            date_source: Some(DateSource::Confirmed),
        };
        let mut form = EventFormState::opportunity(OpportunityId(3), &draft, false);
        assert!(
            form.inputs[DESCRIPTION]
                .value()
                .contains("https://devfest.example/")
        );
        let Outcome::Save {
            entry,
            date_source,
            target,
            ..
        } = form.on_key(key(KeyCode::Enter), Some("America/Lima"))
        else {
            panic!("saved");
        };
        assert_eq!(target, Target::Opportunity(OpportunityId(3)));
        assert_eq!(entry.starts_at, starts_at, "the source's exact instant");
        assert_eq!(date_source, DateSource::Confirmed);

        // Changing the time makes it your date.
        form.focus = START;
        form.inputs[START] = LineInput::with_value("09:00");
        let Outcome::Save { date_source, .. } =
            form.on_key(key(KeyCode::Enter), Some("America/Lima"))
        else {
            panic!("saved");
        };
        assert_eq!(date_source, DateSource::User);

        // Without a published date, nothing is filled in.
        let undated = EventDraft {
            starts_at: None,
            ..draft
        };
        let mut form = EventFormState::opportunity(OpportunityId(3), &undated, false);
        assert_eq!(form.inputs[DATE].value(), "");
        assert_eq!(form.on_key(key(KeyCode::Enter), Some("UTC")), Outcome::Open);
        assert!(form.error.as_deref().unwrap().contains("date"));
    }

    #[test]
    fn editing_keeps_the_entry_zone_and_all_day_dates() {
        let trip = CalendarEntry {
            id: 2,
            opportunity_id: None,
            kind: EntryKind::Personal,
            title: "Trip".into(),
            starts_at: sentri_core::dates::all_day(d(2026, 12, 24)),
            ends_at: Some(sentri_core::dates::all_day(d(2026, 12, 27))),
            all_day: true,
            notes: None,
            location: None,
            time_zone: None,
            origin: sentri_core::calendar::Origin::Local,
            google: None,
            sync_state: sentri_core::calendar::SyncState::Local,
            date_source: None,
        };
        let form = EventFormState::edit(&trip, true);
        assert_eq!(form.inputs[DATE].value(), "2026-12-24");
        assert_eq!(form.inputs[START].value(), "", "still all-day");
        assert_eq!(form.inputs[END_DATE].value(), "2026-12-26");
        assert!(!form.can_google, "not in Google: publish it with p instead");
    }
}
