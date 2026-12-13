//! SENTRI's own calendar entries and the Google Calendar sync policy.
//!
//! Adding something to the calendar is not enrolling in it: entries only
//! record dates the user wants to see.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::profile::contains_term;
use crate::{Modality, Opportunity, Profile};

/// What a calendar entry represents. Each one is kept separate on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// The event itself (conference, meetup, hackathon…).
    Event,
    /// Application or registration deadline.
    Deadline,
    CourseStart,
    CourseEnd,
    Reminder,
    /// Created by hand, not linked to an opportunity.
    #[default]
    Personal,
}

impl EntryKind {
    pub const ALL: [Self; 6] = [
        Self::Event,
        Self::Deadline,
        Self::CourseStart,
        Self::CourseEnd,
        Self::Reminder,
        Self::Personal,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::Deadline => "deadline",
            Self::CourseStart => "course_start",
            Self::CourseEnd => "course_end",
            Self::Reminder => "reminder",
            Self::Personal => "personal",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Event => "Event",
            Self::Deadline => "Deadline",
            Self::CourseStart => "Course starts",
            Self::CourseEnd => "Course ends",
            Self::Reminder => "Reminder",
            Self::Personal => "Personal",
        }
    }

    pub const fn icon(self) -> &'static str {
        match self {
            Self::Event => "◷",
            Self::Deadline => "⏳",
            Self::CourseStart => "▶",
            Self::CourseEnd => "■",
            Self::Reminder => "⏰",
            Self::Personal => "•",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// An entry in SENTRI's calendar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarEntry {
    pub id: i64,
    pub opportunity_id: Option<i64>,
    pub kind: EntryKind,
    pub title: String,
    pub starts_at: DateTime<Utc>,
    pub ends_at: Option<DateTime<Utc>>,
    pub all_day: bool,
    /// Description (plain text; Google may send HTML).
    pub notes: Option<String>,
    pub location: Option<String>,
    /// IANA zone the times were written in; `None` means the system zone.
    pub time_zone: Option<String>,
    pub origin: Origin,
    /// Set once linked to a Google Calendar event.
    pub google: Option<GoogleLink>,
    pub sync_state: SyncState,
    /// For opportunity dates: confirmed by the source or typed by you.
    pub date_source: Option<DateSource>,
}

impl CalendarEntry {
    /// The editable fields.
    pub fn fields(&self) -> EventFields {
        EventFields {
            title: self.title.clone(),
            description: self.notes.clone(),
            location: self.location.clone(),
            starts_at: self.starts_at,
            ends_at: self.ends_at,
            all_day: self.all_day,
            time_zone: self.time_zone.clone(),
        }
    }

    /// Linked to an event that exists in Google.
    pub fn in_google(&self) -> bool {
        self.google.is_some() && self.sync_state != SyncState::Local
    }

    /// An invitation organized by someone else: SENTRI never edits it.
    pub fn read_only(&self) -> bool {
        self.google.as_ref().is_some_and(|g| !g.editable)
    }
}

/// Where an entry comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Created in SENTRI (it may also be published to Google).
    #[default]
    Local,
    /// Imported from Google Calendar.
    Google,
}

impl Origin {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Google => "google",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "local" => Some(Self::Local),
            "google" => Some(Self::Google),
            _ => None,
        }
    }
}

/// How an entry stands with Google Calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SyncState {
    /// Only in SENTRI.
    #[default]
    Local,
    /// Same as the last version seen in Google.
    Synced,
    /// Changed in SENTRI; not sent to Google yet.
    Modified,
    /// Changed on both sides: both versions are kept until you choose.
    Conflict,
    /// Deleted in Google; kept here until you decide.
    RemoteDeleted,
}

impl SyncState {
    pub const ALL: [Self; 5] = [
        Self::Local,
        Self::Synced,
        Self::Modified,
        Self::Conflict,
        Self::RemoteDeleted,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Synced => "synced",
            Self::Modified => "modified",
            Self::Conflict => "conflict",
            Self::RemoteDeleted => "remote_deleted",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Local => "only in SENTRI",
            Self::Synced => "synced with Google",
            Self::Modified => "changed here, not sent to Google",
            Self::Conflict => "conflict: changed here and in Google",
            Self::RemoteDeleted => "deleted in Google, kept here",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|x| x.as_str() == s)
    }
}

/// Whether a date came from the source or was typed by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateSource {
    /// Published by the opportunity's source.
    Confirmed,
    /// Entered by you; not an official date.
    User,
}

impl DateSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::User => "user",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "confirmed" => Some(Self::Confirmed),
            "user" => Some(Self::User),
            _ => None,
        }
    }
}

/// The link between an entry and a Google Calendar event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct GoogleLink {
    pub calendar_id: String,
    pub event_id: String,
    /// Version of the event last seen in Google.
    pub etag: Option<String>,
    pub updated: Option<DateTime<Utc>>,
    pub html_link: Option<String>,
    /// `confirmed` or `tentative`.
    pub status: Option<String>,
    /// Set for an instance of a recurring series.
    pub recurring_event_id: Option<String>,
    /// You organize it (false for invitations, which SENTRI never edits).
    pub editable: bool,
}

/// What can be edited in an event, on either side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct EventFields {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub starts_at: DateTime<Utc>,
    /// For all-day events, midnight UTC of the exclusive end day.
    pub ends_at: Option<DateTime<Utc>>,
    pub all_day: bool,
    /// IANA zone the times were written in.
    pub time_zone: Option<String>,
}

/// One editable field, to compare versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Title,
    Description,
    Location,
    Start,
    End,
    AllDay,
    TimeZone,
}

impl Field {
    pub const ALL: [Self; 7] = [
        Self::Title,
        Self::Description,
        Self::Location,
        Self::Start,
        Self::End,
        Self::AllDay,
        Self::TimeZone,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "description",
            Self::Location => "location",
            Self::Start => "start",
            Self::End => "end",
            Self::AllDay => "all day",
            Self::TimeZone => "time zone",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_lowercase().replace(['-', '_'], " ");
        Self::ALL.into_iter().find(|f| f.label() == s)
    }
}

impl EventFields {
    fn same(&self, other: &Self, field: Field) -> bool {
        match field {
            Field::Title => self.title == other.title,
            Field::Description => self.description == other.description,
            Field::Location => self.location == other.location,
            Field::Start => self.starts_at == other.starts_at,
            Field::End => self.ends_at == other.ends_at,
            Field::AllDay => self.all_day == other.all_day,
            Field::TimeZone => self.time_zone == other.time_zone,
        }
    }

    /// Fields that differ.
    pub fn changed(&self, other: &Self) -> Vec<Field> {
        Field::ALL
            .into_iter()
            .filter(|f| !self.same(other, *f))
            .collect()
    }

    /// `self` with the `fields` of `other`.
    #[must_use]
    pub fn take(&self, other: &Self, fields: &[Field]) -> Self {
        let mut out = self.clone();
        for field in fields {
            match field {
                Field::Title => out.title.clone_from(&other.title),
                Field::Description => out.description.clone_from(&other.description),
                Field::Location => out.location.clone_from(&other.location),
                Field::Start => out.starts_at = other.starts_at,
                Field::End => out.ends_at = other.ends_at,
                Field::AllDay => out.all_day = other.all_day,
                Field::TimeZone => out.time_zone.clone_from(&other.time_zone),
            }
        }
        out
    }
}

/// The Google event id SENTRI gives an entry it publishes: stable for the
/// same entry of the same installation, so a repeated insert is detected
/// (Google answers 409) instead of creating a duplicate. Base32hex
/// (`0-9a-v`), as Google requires.
pub fn google_event_id(installation: &str, entry_id: i64) -> String {
    use sha2::{Digest, Sha256};
    const DIGITS: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
    // 25 base32hex characters = 125 bits of the digest.
    let digest = Sha256::digest(format!("{installation}:{entry_id}").as_bytes());
    let mut out = String::from("sentri");
    let mut bits: u32 = 0;
    let mut acc: u32 = 0;
    for byte in digest.iter().take(16) {
        acc = (acc << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(DIGITS[((acc >> bits) & 31) as usize]));
        }
    }
    out
}

/// The dates of an opportunity that can become calendar entries.
pub fn schedulable_dates(o: &Opportunity) -> Vec<(EntryKind, DateTime<Utc>)> {
    let learning = o.category.is_learning();
    let mut out = Vec::new();
    if let Some(start) = o.dates.starts_at {
        out.push((
            if learning {
                EntryKind::CourseStart
            } else {
                EntryKind::Event
            },
            start,
        ));
    }
    if learning && let Some(end) = o.dates.ends_at {
        out.push((EntryKind::CourseEnd, end));
    }
    if let Some(deadline) = o.dates.deadline {
        out.push((EntryKind::Deadline, deadline));
    }
    out
}

/// A calendar event proposed for an opportunity, for you to review before
/// it is saved. Only dates published by the source are filled in: with no
/// date, `starts_at` is `None` and you have to enter one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDraft {
    pub kind: EntryKind,
    pub title: String,
    /// Summary plus the original link.
    pub description: Option<String>,
    pub location: Option<String>,
    pub starts_at: Option<DateTime<Utc>>,
    pub ends_at: Option<DateTime<Utc>>,
    /// The source gave a date without a time.
    pub all_day: bool,
    /// `Confirmed` when the date comes from the source; `None` while no date.
    pub date_source: Option<DateSource>,
}

/// Proposes an event for `o`: its start (event or course), else its
/// deadline, else no date. Never estimates.
pub fn draft_for(o: &Opportunity) -> EventDraft {
    let learning = o.category.is_learning();
    let start_kind = if learning {
        EntryKind::CourseStart
    } else {
        EntryKind::Event
    };
    let (kind, starts_at, ends_at) = match (o.dates.starts_at, o.dates.deadline) {
        (Some(start), _) => (
            start_kind,
            Some(start),
            o.dates.ends_at.filter(|end| !learning && *end >= start),
        ),
        (None, Some(deadline)) => (EntryKind::Deadline, Some(deadline), None),
        (None, None) => (start_kind, None, None),
    };
    let mut description = o
        .summary
        .as_deref()
        .map(|s| crate::text::clean(s, 1000))
        .filter(|s| !s.is_empty())
        .unwrap_or_default();
    if !o.original_url.is_empty() {
        if !description.is_empty() {
            description.push_str("\n\n");
        }
        description.push_str(&o.original_url);
    }
    EventDraft {
        kind,
        title: o.title.clone(),
        description: Some(description).filter(|d| !d.is_empty()),
        location: o.location.clone().filter(|l| !l.trim().is_empty()),
        all_day: starts_at.is_some_and(crate::dates::is_all_day),
        starts_at,
        ends_at,
        date_source: starts_at.map(|_| DateSource::Confirmed),
    }
}

/// How an opportunity's dates should reach Google Calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncPolicy {
    Automatic,
    Manual,
    /// No concrete date: nothing to create.
    Never,
}

/// Sync rules: in-person events in the home city and online events sync
/// automatically; international in-person events need manual confirmation;
/// items without dates never create events.
pub fn sync_policy(o: &Opportunity, profile: &Profile) -> SyncPolicy {
    if schedulable_dates(o).is_empty() {
        return SyncPolicy::Never;
    }
    let place = [o.location.as_deref(), o.country.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let in_home_city = profile
        .home_city
        .as_deref()
        .is_some_and(|c| contains_term(&place, &c.to_lowercase()));
    match o.modality {
        Modality::Online => SyncPolicy::Automatic,
        Modality::InPerson | Modality::Hybrid if in_home_city => SyncPolicy::Automatic,
        _ => SyncPolicy::Manual,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanonicalUrl, Category, SourceKind};
    use chrono::Duration;

    fn opp(category: Category) -> Opportunity {
        let url = CanonicalUrl::parse("https://x.example/").unwrap();
        let mut o = Opportunity::new(SourceKind::Manual, "m", url.as_str(), &url, "X", Utc::now());
        o.category = category;
        o
    }

    fn profile() -> Profile {
        Profile {
            home_city: Some("Cusco".into()),
            ..Profile::default()
        }
    }

    #[test]
    fn drafts_use_only_published_dates() {
        let now = Utc::now();
        let mut event = opp(Category::Conference);
        event.summary = Some("Talks about Rust".into());
        event.location = Some("Lima".into());
        event.dates.starts_at = Some(now);
        event.dates.ends_at = Some(now + Duration::hours(8));
        let d = draft_for(&event);
        assert_eq!(d.kind, EntryKind::Event);
        assert_eq!(
            (d.starts_at, d.ends_at),
            (Some(now), Some(now + Duration::hours(8)))
        );
        assert_eq!(d.date_source, Some(DateSource::Confirmed));
        let description = d.description.unwrap();
        assert!(description.starts_with("Talks about Rust"));
        assert!(
            description.ends_with("https://x.example/"),
            "original link kept"
        );
        assert_eq!(d.location.as_deref(), Some("Lima"));

        let mut scholarship = opp(Category::Scholarship);
        let day = crate::dates::all_day(now.date_naive());
        scholarship.dates.deadline = Some(day);
        let d = draft_for(&scholarship);
        assert_eq!(d.kind, EntryKind::Deadline);
        assert!(d.all_day, "a date without a time stays all-day");

        let undated = draft_for(&opp(Category::Hackathon));
        assert_eq!(undated.starts_at, None, "no invented date");
        assert_eq!(undated.date_source, None);
    }

    #[test]
    fn distinguishes_event_course_and_deadline_dates() {
        let now = Utc::now();
        let mut course = opp(Category::Course);
        course.dates.starts_at = Some(now);
        course.dates.ends_at = Some(now + Duration::days(30));
        course.dates.deadline = Some(now - Duration::days(1));
        let kinds: Vec<EntryKind> = schedulable_dates(&course)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            kinds,
            [
                EntryKind::CourseStart,
                EntryKind::CourseEnd,
                EntryKind::Deadline
            ]
        );

        let mut meetup = opp(Category::Meetup);
        meetup.dates.starts_at = Some(now);
        assert_eq!(schedulable_dates(&meetup)[0].0, EntryKind::Event);
    }

    #[test]
    fn google_ids_are_stable_base32hex_and_distinct() {
        let a = google_event_id("install-1", 7);
        assert_eq!(a, google_event_id("install-1", 7), "stable");
        assert_ne!(a, google_event_id("install-1", 8));
        assert_ne!(a, google_event_id("install-2", 7));
        assert!((5..=1024).contains(&a.len()));
        assert!(
            a.chars()
                .all(|c| c.is_ascii_digit() || ('a'..='v').contains(&c))
        );
    }

    #[test]
    fn fields_diff_and_merge_by_choice() {
        let now = Utc::now();
        let local = EventFields {
            title: "Rust meetup".into(),
            location: Some("Lima".into()),
            starts_at: now,
            ..EventFields::default()
        };
        let remote = EventFields {
            title: "Rust meetup (moved)".into(),
            location: Some("Lima".into()),
            starts_at: now + Duration::hours(1),
            ..EventFields::default()
        };
        assert_eq!(local.changed(&remote), [Field::Title, Field::Start]);
        let merged = local.take(&remote, &[Field::Start]);
        assert_eq!(merged.title, "Rust meetup", "local title kept");
        assert_eq!(merged.starts_at, remote.starts_at, "remote start taken");
        assert_eq!(Field::parse("all-day"), Some(Field::AllDay));
        assert_eq!(
            SyncState::parse("remote_deleted"),
            Some(SyncState::RemoteDeleted)
        );
    }

    #[test]
    fn applies_sync_rules() {
        let mut o = opp(Category::Meetup);
        assert_eq!(sync_policy(&o, &profile()), SyncPolicy::Never, "no date");
        o.dates.starts_at = Some(Utc::now());
        o.modality = Modality::Online;
        assert_eq!(sync_policy(&o, &profile()), SyncPolicy::Automatic);
        o.modality = Modality::InPerson;
        o.location = Some("Cusco, Perú".into());
        assert_eq!(sync_policy(&o, &profile()), SyncPolicy::Automatic);
        o.location = Some("Berlin".into());
        assert_eq!(sync_policy(&o, &profile()), SyncPolicy::Manual);
    }
}
