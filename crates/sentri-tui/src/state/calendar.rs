//! Calendar section state: views, date navigation and entry editing.

use std::collections::HashMap;

use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_app::{CalendarData, GoogleStatus, NewEntry};
use sentri_core::calendar::{EventFields, Field, Origin, SyncState};
use sentri_core::{CalendarEntry, Category, EntryKind, FeedItem, OpportunityId};

use super::calendar_form::{EventFormState, Outcome, Target};
use crate::input::LineInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CalView {
    #[default]
    Month,
    Week,
    Day,
    Agenda,
}

impl CalView {
    pub fn from_name(s: &str) -> Self {
        match s {
            "week" => Self::Week,
            "day" => Self::Day,
            "agenda" => Self::Agenda,
            _ => Self::Month,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Month => "Month",
            Self::Week => "Week",
            Self::Day => "Day",
            Self::Agenda => "Agenda",
        }
    }

    const fn next(self) -> Self {
        match self {
            Self::Month => Self::Week,
            Self::Week => Self::Day,
            Self::Day => Self::Agenda,
            Self::Agenda => Self::Month,
        }
    }
}

/// One thing shown on the calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalItem {
    pub at: DateTime<Utc>,
    pub date: NaiveDate,
    /// Local `HH:MM`, or `None` for all-day items.
    pub time: Option<String>,
    pub title: String,
    pub kind: EntryKind,
    pub category: Option<Category>,
    /// SENTRI entry id when it is in the calendar; `None` for suggestions.
    pub entry_id: Option<i64>,
    pub opportunity_id: Option<OpportunityId>,
    /// The entry itself (origin, Google link, sync state); `None` for
    /// suggestions.
    pub entry: Option<Box<CalendarEntry>>,
}

/// Where an item comes from, as shown on the calendar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Only in SENTRI.
    Local,
    /// Created in SENTRI and published to Google.
    Published,
    /// Imported from Google Calendar.
    Google,
    /// A dated opportunity not added yet.
    Suggestion,
}

impl Source {
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Local => "▪",
            Self::Published => "↑",
            Self::Google => "G",
            Self::Suggestion => "·",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Local => "SENTRI only",
            Self::Published => "SENTRI, published to Google",
            Self::Google => "Google Calendar",
            Self::Suggestion => "suggestion (not added)",
        }
    }
}

impl CalItem {
    pub const fn is_scheduled(&self) -> bool {
        self.entry_id.is_some()
    }

    pub fn source(&self) -> Source {
        match &self.entry {
            None => Source::Suggestion,
            Some(e) if e.origin == Origin::Google => Source::Google,
            Some(e) if e.in_google() => Source::Published,
            Some(_) => Source::Local,
        }
    }

    /// Needs attention: changed here, in conflict, or deleted in Google.
    pub fn sync_state(&self) -> SyncState {
        self.entry
            .as_ref()
            .map_or(SyncState::Local, |e| e.sync_state)
    }
}

/// The quick one-line entry (`+`) when open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalInput {
    New(LineInput),
}

/// A window open over the calendar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    /// Everything about one entry, with its actions.
    Detail(Box<CalendarEntry>),
    /// Asks before deleting; for an entry in Google it asks where.
    Delete(Box<CalendarEntry>),
    /// Asks before sending an entry to Google Calendar.
    Publish(Box<CalendarEntry>),
    /// Both versions of an entry changed here and in Google.
    Conflict(Box<ConflictChoice>),
}

/// Choosing, field by field, between your version and Google's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictChoice {
    pub entry: CalendarEntry,
    pub remote: EventFields,
    /// Fields that differ, with `true` when Google's value is chosen.
    pub fields: Vec<(Field, bool)>,
    pub cursor: usize,
}

impl ConflictChoice {
    pub fn new(entry: CalendarEntry, remote: EventFields) -> Self {
        let fields = entry
            .fields()
            .changed(&remote)
            .into_iter()
            .map(|f| (f, false))
            .collect();
        Self {
            entry,
            remote,
            fields,
            cursor: 0,
        }
    }

    pub fn from_google(&self) -> Vec<Field> {
        self.fields
            .iter()
            .filter(|(_, google)| *google)
            .map(|(f, _)| *f)
            .collect()
    }
}

/// Work the calendar asks the runtime to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalEffect {
    Load(DateTime<Utc>, DateTime<Utc>),
    Create(NewEntry),
    /// What the event form saves; `publish` only after its explicit `y`.
    Save {
        target: Target,
        entry: NewEntry,
        date_source: sentri_core::calendar::DateSource,
        publish: bool,
    },
    /// Propose the event of an opportunity, to review in the form.
    LoadDraft(OpportunityId),
    /// Delete here only (an entry in Google stays there).
    Delete(i64),
    /// Delete in Google Calendar and here (confirmed).
    DeleteInGoogle(i64),
    /// Send to Google Calendar (confirmed).
    Publish(i64),
    /// Keep only in SENTRI, dropping the Google link.
    Unlink(i64),
    /// Read the Google version of an entry in conflict.
    LoadConflict(i64),
    /// Settle a conflict here, taking these fields from Google.
    Resolve(i64, Vec<Field>),
    /// Read changes from Google Calendar.
    Sync,
    OpenLink(String),
    Open(Box<FeedItem>),
    Message(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarState {
    pub view: CalView,
    pub cursor: NaiveDate,
    pub today: NaiveDate,
    pub items: Vec<CalItem>,
    pub opportunities: HashMap<i64, FeedItem>,
    /// Index of the selected item within the cursor day (or agenda).
    pub selected: usize,
    pub input: Option<CalInput>,
    pub dialog: Option<Dialog>,
    pub loaded: Option<(NaiveDate, NaiveDate)>,
    /// Weeks start on Sunday instead of Monday.
    pub sunday_first: bool,
    /// Google Calendar state (local data only); `None` until loaded.
    pub google: Option<Box<GoogleStatus>>,
    /// A sync started from here is running.
    pub syncing: bool,
    /// The event form, over any section (an opportunity can be added from
    /// its detail).
    pub form: Option<Box<EventFormState>>,
    /// Your IANA zone (`[profile] timezone` or the system's).
    pub zone: Option<String>,
}

impl Default for CalendarState {
    fn default() -> Self {
        let today = Local::now().date_naive();
        Self {
            view: CalView::Month,
            cursor: today,
            today,
            items: Vec::new(),
            opportunities: HashMap::new(),
            selected: 0,
            input: None,
            dialog: None,
            loaded: None,
            sunday_first: false,
            google: None,
            syncing: false,
            form: None,
            zone: None,
        }
    }
}

fn local(date: NaiveDate, time: NaiveTime) -> DateTime<Utc> {
    Local
        .from_local_datetime(&date.and_time(time))
        .earliest()
        .map_or_else(|| date.and_time(time).and_utc(), |d| d.with_timezone(&Utc))
}

pub fn first_of_month(d: NaiveDate) -> NaiveDate {
    d.with_day(1).unwrap_or(d)
}

pub fn add_months(d: NaiveDate, months: i32) -> NaiveDate {
    let total = d.year() * 12 + i32::try_from(d.month0()).unwrap_or(0) + months;
    let year = total.div_euclid(12);
    let month = u32::try_from(total.rem_euclid(12)).unwrap_or(0) + 1;
    (0..4)
        .find_map(|back| NaiveDate::from_ymd_opt(year, month, d.day().saturating_sub(back)))
        .unwrap_or(d)
}

/// Monday of the week containing `d`.
pub fn week_start(d: NaiveDate) -> NaiveDate {
    d - Duration::days(i64::from(d.weekday().num_days_from_monday()))
}

/// First day of the week containing `d`, Sunday-first when `sunday`.
pub fn week_start_on(d: NaiveDate, sunday: bool) -> NaiveDate {
    if sunday {
        d - Duration::days(i64::from(d.weekday().num_days_from_sunday()))
    } else {
        week_start(d)
    }
}

/// Parses `[HH:MM[-HH:MM]] title` (or `remind title`) on `date`.
pub fn parse_entry(text: &str, date: NaiveDate) -> Result<NewEntry, String> {
    let mut rest = text.trim();
    let mut kind = EntryKind::Personal;
    if let Some(r) = rest.strip_prefix("remind ") {
        kind = EntryKind::Reminder;
        rest = r.trim();
    }
    let (start, end, title) = match rest.split_once(' ') {
        Some((times, title)) if times.chars().next().is_some_and(|c| c.is_ascii_digit()) => {
            let (a, b) = times
                .split_once('-')
                .map_or((times, None), |(a, b)| (a, Some(b)));
            let parse = |t: &str| {
                NaiveTime::parse_from_str(t, "%H:%M").map_err(|_| format!("invalid time {t:?}"))
            };
            (Some(parse(a)?), b.map(parse).transpose()?, title)
        }
        _ => (None, None, rest),
    };
    if title.trim().is_empty() {
        return Err("Write a title, e.g. \"18:00-20:00 Rust meetup\"".into());
    }
    let starts_at = start.map_or_else(|| sentri_core::dates::all_day(date), |t| local(date, t));
    let ends_at = end.map(|e| local(date, e));
    if ends_at.is_some_and(|e| e < starts_at) {
        return Err("The end time is before the start time".into());
    }
    Ok(NewEntry {
        kind,
        title: title.trim().to_owned(),
        starts_at,
        ends_at,
        all_day: start.is_none(),
        ..NewEntry::default()
    })
}

fn to_item(
    at: DateTime<Utc>,
    all_day: bool,
    title: String,
    kind: EntryKind,
    category: Option<Category>,
    opportunity_id: Option<OpportunityId>,
    entry: Option<CalendarEntry>,
) -> CalItem {
    let local = at.with_timezone(&Local);
    let whole_day = all_day || sentri_core::dates::is_all_day(at);
    CalItem {
        at,
        date: sentri_core::dates::calendar_date(at, |d| d.with_timezone(&Local).date_naive()),
        time: (!whole_day).then(|| local.format("%H:%M").to_string()),
        title,
        kind,
        category,
        entry_id: entry.as_ref().map(|e| e.id),
        opportunity_id,
        entry: entry.map(Box::new),
    }
}

impl CalendarState {
    /// Opens the conflict of `entry` with Google's version.
    pub fn open_conflict(&mut self, entry: CalendarEntry, remote: EventFields) {
        self.dialog = Some(Dialog::Conflict(Box::new(ConflictChoice::new(
            entry, remote,
        ))));
    }

    /// Range to load for the current cursor and view (generous, so moving
    /// around rarely needs a new query).
    fn range(&self) -> (NaiveDate, NaiveDate) {
        match self.view {
            CalView::Agenda => (self.cursor, self.cursor + Duration::days(90)),
            _ => (
                week_start(first_of_month(add_months(self.cursor, -1))),
                first_of_month(add_months(self.cursor, 2)) + Duration::days(7),
            ),
        }
    }

    /// Requests data when the cursor left the loaded range.
    pub fn ensure_loaded(&mut self) -> Option<CalEffect> {
        let (from, to) = self.range();
        let covered = self.loaded.is_some_and(|(a, b)| {
            a <= self.cursor && self.cursor < b && (self.view != CalView::Agenda || a == from)
        });
        if covered {
            return None;
        }
        self.loaded = Some((from, to));
        Some(CalEffect::Load(
            local(from, NaiveTime::MIN),
            local(to, NaiveTime::MIN),
        ))
    }

    pub fn reload(&mut self) -> Option<CalEffect> {
        self.loaded = None;
        self.ensure_loaded()
    }

    pub fn set_data(&mut self, data: CalendarData) {
        let mut items = Vec::new();
        let mut opportunities = HashMap::new();
        for e in data.entries {
            let category = e
                .opportunity_id
                .and_then(|id| self.opportunities.get(&id))
                .map(|i| i.opportunity.category);
            items.push(to_item(
                e.starts_at,
                e.all_day,
                e.title.clone(),
                e.kind,
                category,
                e.opportunity_id.map(OpportunityId),
                Some(e),
            ));
        }
        for item in data.suggestions {
            for (kind, at) in sentri_core::calendar::schedulable_dates(&item.opportunity) {
                items.push(to_item(
                    at,
                    false,
                    item.opportunity.title.clone(),
                    kind,
                    Some(item.opportunity.category),
                    Some(item.id),
                    None,
                ));
            }
            opportunities.insert(item.id.0, item);
        }
        items.sort_by(|a, b| a.at.cmp(&b.at).then(a.title.cmp(&b.title)));
        self.items = items;
        self.opportunities.extend(opportunities);
        self.selected = 0;
    }

    pub fn items_on(&self, date: NaiveDate) -> Vec<&CalItem> {
        self.items.iter().filter(|i| i.date == date).collect()
    }

    /// Items in the agenda list (from the cursor on).
    pub fn agenda(&self) -> Vec<&CalItem> {
        self.items
            .iter()
            .filter(|i| i.date >= self.cursor)
            .collect()
    }

    pub fn selected_item(&self) -> Option<&CalItem> {
        let list = if self.view == CalView::Agenda {
            self.agenda()
        } else {
            self.items_on(self.cursor)
        };
        list.get(self.selected).copied()
    }

    fn move_days(&mut self, days: i64) {
        self.cursor += Duration::days(days);
        self.selected = 0;
    }

    fn move_period(&mut self, forward: bool) {
        let sign = if forward { 1 } else { -1 };
        match self.view {
            CalView::Month => {
                self.cursor = add_months(self.cursor, sign);
                self.selected = 0;
            }
            CalView::Week => self.move_days(7 * i64::from(sign)),
            CalView::Day | CalView::Agenda => self.move_days(i64::from(sign)),
        }
    }

    fn connected(&self) -> bool {
        self.google.as_ref().is_some_and(|g| g.is_connected())
    }

    /// Opens the form to review an opportunity's event.
    pub fn open_draft(&mut self, id: OpportunityId, draft: &sentri_core::calendar::EventDraft) {
        self.form = Some(Box::new(EventFormState::opportunity(
            id,
            draft,
            self.connected(),
        )));
    }

    fn open_edit(&mut self, entry: &CalendarEntry) -> Vec<CalEffect> {
        if entry.read_only() {
            return vec![CalEffect::Message(
                "Organized by someone else: change it in Google Calendar.".into(),
            )];
        }
        self.form = Some(Box::new(EventFormState::edit(entry, self.connected())));
        Vec::new()
    }

    /// A key for the open form.
    pub fn on_form_key(&mut self, key: KeyEvent) -> Vec<CalEffect> {
        let Some(mut form) = self.form.take() else {
            return Vec::new();
        };
        match form.on_key(key, self.zone.as_deref()) {
            Outcome::Open => {
                self.form = Some(form);
                Vec::new()
            }
            Outcome::Cancelled => vec![CalEffect::Message("Nothing was saved.".into())],
            Outcome::Save {
                target,
                entry,
                date_source,
                publish,
            } => vec![CalEffect::Save {
                target,
                entry,
                date_source,
                publish,
            }],
        }
    }

    fn on_input_key(&mut self, mut input: CalInput, key: KeyEvent) -> Vec<CalEffect> {
        let CalInput::New(line) = &mut input;
        match key.code {
            KeyCode::Esc => Vec::new(),
            KeyCode::Enter => match parse_entry(&line.value(), self.cursor) {
                Ok(entry) => vec![CalEffect::Create(entry)],
                Err(e) => {
                    self.input = Some(input);
                    vec![CalEffect::Message(e)]
                }
            },
            _ => {
                line.handle(key);
                self.input = Some(input);
                Vec::new()
            }
        }
    }

    /// Asks to publish `entry`, or says why there is nothing to send.
    fn ask_publish(&mut self, entry: Box<CalendarEntry>) -> Vec<CalEffect> {
        let why = if entry.read_only() {
            Some("Organized by someone else: change it in Google Calendar.")
        } else {
            match entry.sync_state {
                SyncState::Synced => Some("Already up to date in Google Calendar."),
                SyncState::Conflict => Some(
                    "Changed here and in Google: open it (Enter) and resolve the conflict first.",
                ),
                SyncState::Local | SyncState::Modified | SyncState::RemoteDeleted => None,
            }
        };
        if let Some(why) = why {
            return vec![CalEffect::Message(why.into())];
        }
        let connected = self.google.as_ref().is_some_and(|g| g.is_connected());
        if !connected {
            return vec![CalEffect::Message(
                "Google Calendar is not connected: run `sentri calendar auth connect`.".into(),
            )];
        }
        self.dialog = Some(Dialog::Publish(entry));
        Vec::new()
    }

    fn on_dialog_key(&mut self, dialog: Dialog, key: KeyEvent) -> Vec<CalEffect> {
        let ch = match key.code {
            KeyCode::Char(c) => Some(c),
            _ => None,
        };
        match dialog {
            Dialog::Publish(entry) => match ch {
                Some('y' | 'Y') => vec![CalEffect::Publish(entry.id)],
                _ => vec![CalEffect::Message("Nothing was sent to Google.".into())],
            },
            Dialog::Delete(entry) if entry.in_google() => match ch {
                Some('l') => vec![CalEffect::Delete(entry.id)],
                Some('G') if !entry.read_only() => vec![CalEffect::DeleteInGoogle(entry.id)],
                _ => vec![CalEffect::Message("Nothing was deleted.".into())],
            },
            Dialog::Delete(entry) => match ch {
                Some('y' | 'Y') => vec![CalEffect::Delete(entry.id)],
                _ => Vec::new(),
            },
            Dialog::Conflict(mut choice) => {
                let last = choice.fields.len().saturating_sub(1);
                match key.code {
                    KeyCode::Esc => {
                        return vec![CalEffect::Message("Conflict kept for later.".into())];
                    }
                    KeyCode::Enter => {
                        return vec![CalEffect::Resolve(choice.entry.id, choice.from_google())];
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        choice.cursor = choice.cursor.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        choice.cursor = (choice.cursor + 1).min(last);
                    }
                    KeyCode::Char(' ') | KeyCode::Tab | KeyCode::Left | KeyCode::Right => {
                        if let Some((_, google)) = choice.fields.get_mut(choice.cursor) {
                            *google = !*google;
                        }
                    }
                    KeyCode::Char('g') => choice.fields.iter_mut().for_each(|(_, g)| *g = true),
                    KeyCode::Char('m') => choice.fields.iter_mut().for_each(|(_, g)| *g = false),
                    _ => {}
                }
                self.dialog = Some(Dialog::Conflict(choice));
                Vec::new()
            }
            Dialog::Detail(entry) => match ch {
                Some('e') => self.open_edit(&entry),
                Some('r') if entry.sync_state == SyncState::Conflict => {
                    vec![CalEffect::LoadConflict(entry.id)]
                }
                Some('p') => self.ask_publish(entry),
                Some('x') => {
                    self.dialog = Some(Dialog::Delete(entry));
                    Vec::new()
                }
                Some('o') => {
                    if let Some(link) = entry.google.as_ref().and_then(|g| g.html_link.clone()) {
                        vec![CalEffect::OpenLink(link)]
                    } else {
                        self.dialog = Some(Dialog::Detail(entry));
                        vec![CalEffect::Message("Not in Google Calendar.".into())]
                    }
                }
                Some('u') if entry.google.is_some() => vec![CalEffect::Unlink(entry.id)],
                Some('i') => {
                    let item = entry
                        .opportunity_id
                        .and_then(|id| self.opportunities.get(&id).cloned());
                    if let Some(item) = item {
                        vec![CalEffect::Open(Box::new(item))]
                    } else {
                        self.dialog = Some(Dialog::Detail(entry));
                        Vec::new()
                    }
                }
                _ if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) => {
                    Vec::new()
                }
                _ => {
                    self.dialog = Some(Dialog::Detail(entry));
                    Vec::new()
                }
            },
        }
    }

    /// Moves the cursor or the view; `false` when the key is not a move.
    fn navigate(&mut self, key: KeyEvent) -> bool {
        let agenda = self.view == CalView::Agenda;
        let count = if agenda {
            self.agenda().len()
        } else {
            self.items_on(self.cursor).len()
        };
        match key.code {
            KeyCode::Left | KeyCode::Char('h') => self.move_days(-1),
            KeyCode::Right | KeyCode::Char('l') => self.move_days(1),
            KeyCode::Up | KeyCode::Char('k') if agenda => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') if agenda => {
                self.selected = (self.selected + 1).min(count.saturating_sub(1));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.move_days(if self.view == CalView::Month { -7 } else { -1 });
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.move_days(if self.view == CalView::Month { 7 } else { 1 });
            }
            KeyCode::Char('K') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Char('J') => self.selected = (self.selected + 1).min(count.saturating_sub(1)),
            KeyCode::Char('<' | ',') => self.move_period(false),
            KeyCode::Char('>' | '.') => self.move_period(true),
            KeyCode::Char('t') => {
                self.cursor = self.today;
                self.selected = 0;
            }
            KeyCode::Char('v') => {
                self.view = self.view.next();
                self.selected = 0;
            }
            _ => return false,
        }
        true
    }

    /// Handles a key in the Calendar section. Returns `None` when the key is
    /// not a calendar key (so global bindings apply).
    pub fn on_key(&mut self, key: KeyEvent) -> Option<Vec<CalEffect>> {
        if let Some(input) = self.input.take() {
            return Some(self.on_input_key(input, key));
        }
        if let Some(dialog) = self.dialog.take() {
            return Some(self.on_dialog_key(dialog, key));
        }
        if self.navigate(key) {
            return Some(self.ensure_loaded().into_iter().collect());
        }
        match key.code {
            KeyCode::Char('+') => self.input = Some(CalInput::New(LineInput::default())),
            KeyCode::Char('e') => {
                let entry = self.selected_item()?.entry.clone()?;
                return Some(self.open_edit(&entry));
            }
            KeyCode::Char('n') => {
                self.form = Some(Box::new(EventFormState::new_on(
                    self.cursor,
                    self.connected(),
                )));
            }
            KeyCode::Char('x') => {
                if let Some(entry) = self.selected_item().and_then(|i| i.entry.clone()) {
                    self.dialog = Some(Dialog::Delete(entry));
                } else {
                    return Some(vec![CalEffect::Message(
                        "Only calendar entries can be deleted; suggestions are just dates of opportunities.".into(),
                    )]);
                }
            }
            KeyCode::Char('p') => {
                let entry = self.selected_item()?.entry.clone()?;
                return Some(self.ask_publish(entry));
            }
            KeyCode::Char('o') => {
                let link = self
                    .selected_item()?
                    .entry
                    .as_ref()?
                    .google
                    .as_ref()?
                    .html_link
                    .clone()?;
                return Some(vec![CalEffect::OpenLink(link)]);
            }
            KeyCode::Char('a') => {
                let item = self.selected_item()?;
                if item.is_scheduled() {
                    return Some(vec![CalEffect::Message("Already in your calendar.".into())]);
                }
                return Some(vec![CalEffect::LoadDraft(item.opportunity_id?)]);
            }
            KeyCode::Enter => {
                let selected = self.selected_item()?;
                if let Some(entry) = selected.entry.clone() {
                    self.dialog = Some(Dialog::Detail(entry));
                    return Some(Vec::new());
                }
                let id = selected.opportunity_id?;
                let item = self.opportunities.get(&id.0)?.clone();
                return Some(vec![CalEffect::Open(Box::new(item))]);
            }
            KeyCode::Char('g') => {
                if self.syncing {
                    return Some(vec![CalEffect::Message("Already syncing…".into())]);
                }
                self.syncing = true;
                return Some(vec![CalEffect::Sync]);
            }
            _ => return None,
        }
        Some(self.ensure_loaded().into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn month_arithmetic_clamps_days() {
        assert_eq!(add_months(date(2026, 1, 31), 1), date(2026, 2, 28));
        assert_eq!(add_months(date(2026, 12, 15), 1), date(2027, 1, 15));
        assert_eq!(add_months(date(2026, 1, 15), -1), date(2025, 12, 15));
        assert_eq!(week_start(date(2026, 11, 13)), date(2026, 11, 9));
        assert_eq!(week_start_on(date(2026, 11, 13), true), date(2026, 11, 8));
        assert_eq!(CalView::from_name("agenda"), CalView::Agenda);
    }

    #[test]
    fn parses_quick_entries() {
        let d = date(2026, 11, 20);
        let e = parse_entry("18:00-20:00 Rust meetup", d).unwrap();
        assert_eq!(e.title, "Rust meetup");
        assert!(!e.all_day && e.ends_at.is_some());
        let r = parse_entry("remind Send CV", d).unwrap();
        assert_eq!(r.kind, EntryKind::Reminder);
        assert!(r.all_day);
        assert!(parse_entry("25:00 Bad", d).is_err());
        assert!(parse_entry("20:00-18:00 Backwards", d).is_err());
        assert!(parse_entry("   ", d).is_err());
    }

    #[test]
    fn navigates_and_creates_entries() {
        let mut c = CalendarState {
            cursor: date(2026, 11, 13),
            ..CalendarState::default()
        };
        assert!(matches!(c.ensure_loaded(), Some(CalEffect::Load(..))));
        assert_eq!(c.ensure_loaded(), None, "already loaded");
        c.on_key(key(KeyCode::Char('l')));
        assert_eq!(c.cursor, date(2026, 11, 14));
        c.on_key(key(KeyCode::Char('j')));
        assert_eq!(c.cursor, date(2026, 11, 21), "month view moves by weeks");
        c.on_key(key(KeyCode::Char('>')));
        assert_eq!(c.cursor, date(2026, 12, 21));
        c.on_key(key(KeyCode::Char('v')));
        assert_eq!(c.view, CalView::Week);

        c.on_key(key(KeyCode::Char('+')));
        for ch in "Study".chars() {
            c.on_key(key(KeyCode::Char(ch)));
        }
        let effects = c.on_key(key(KeyCode::Enter)).unwrap();
        assert!(matches!(&effects[0], CalEffect::Create(e) if e.title == "Study"));
        assert_eq!(
            c.on_key(key(KeyCode::Char('Z'))),
            None,
            "not a calendar key"
        );
    }

    fn entry(id: i64, sync_state: SyncState, linked: bool) -> CalendarEntry {
        CalendarEntry {
            id,
            opportunity_id: None,
            kind: EntryKind::Personal,
            title: format!("Entry {id}"),
            starts_at: Utc::now(),
            ends_at: None,
            all_day: false,
            notes: None,
            location: None,
            time_zone: None,
            origin: Origin::Local,
            google: linked.then(|| sentri_core::calendar::GoogleLink {
                calendar_id: "primary".into(),
                event_id: format!("sentri{id}"),
                etag: Some("1".into()),
                html_link: Some("https://calendar.google.com/x".into()),
                editable: true,
                ..sentri_core::calendar::GoogleLink::default()
            }),
            sync_state,
            date_source: None,
        }
    }

    fn with_entry(e: CalendarEntry) -> CalendarState {
        let mut c = CalendarState::default();
        let today = c.cursor;
        c.items = vec![CalItem {
            at: Utc::now(),
            date: today,
            time: None,
            title: e.title.clone(),
            kind: EntryKind::Personal,
            category: None,
            entry_id: Some(e.id),
            opportunity_id: None,
            entry: Some(Box::new(e)),
        }];
        c.loaded = Some((today - Duration::days(40), today + Duration::days(40)));
        c
    }

    #[test]
    fn deleting_requires_an_entry_and_confirmation() {
        let mut c = with_entry(entry(4, SyncState::Local, false));
        assert_eq!(c.on_key(key(KeyCode::Char('x'))), Some(vec![]));
        assert!(matches!(c.dialog, Some(Dialog::Delete(_))));
        assert_eq!(
            c.on_key(key(KeyCode::Char('y'))),
            Some(vec![CalEffect::Delete(4)])
        );
    }

    #[test]
    fn deleting_a_published_entry_asks_where() {
        let mut c = with_entry(entry(5, SyncState::Synced, true));
        c.on_key(key(KeyCode::Char('x')));
        assert_eq!(
            c.on_key(key(KeyCode::Char('l'))),
            Some(vec![CalEffect::Delete(5)]),
            "l deletes here only"
        );
        c.on_key(key(KeyCode::Char('x')));
        assert_eq!(
            c.on_key(key(KeyCode::Char('y'))),
            Some(vec![CalEffect::Message("Nothing was deleted.".into())]),
            "y is not an answer for a Google entry"
        );
        c.on_key(key(KeyCode::Char('x')));
        assert_eq!(
            c.on_key(KeyEvent::new(KeyCode::Char('G'), KeyModifiers::SHIFT)),
            Some(vec![CalEffect::DeleteInGoogle(5)])
        );
    }

    #[test]
    fn publishing_needs_a_connection_and_a_yes() {
        let mut c = with_entry(entry(6, SyncState::Local, false));
        let effects = c.on_key(key(KeyCode::Char('p'))).unwrap();
        assert!(matches!(&effects[0], CalEffect::Message(m) if m.contains("not connected")));
        c.google = Some(Box::new(sentri_app::GoogleStatus {
            client: Err(String::new()),
            keyring: sentri_app::secrets::StoreStatus::Available,
            connection: sentri_app::Connection::Connected,
            calendar_id: "primary".into(),
            sync: sentri_app::CalendarSync::default(),
            pending: 0,
            next_auto: None,
        }));
        assert_eq!(c.on_key(key(KeyCode::Char('p'))), Some(vec![]));
        assert!(matches!(c.dialog, Some(Dialog::Publish(_))));
        assert_eq!(
            c.on_key(key(KeyCode::Char('n'))),
            Some(vec![CalEffect::Message(
                "Nothing was sent to Google.".into()
            )])
        );
        c.on_key(key(KeyCode::Char('p')));
        assert_eq!(
            c.on_key(key(KeyCode::Char('y'))),
            Some(vec![CalEffect::Publish(6)])
        );

        let mut synced = with_entry(entry(7, SyncState::Synced, true));
        synced.google = c.google.clone();
        let effects = synced.on_key(key(KeyCode::Char('p'))).unwrap();
        assert!(matches!(&effects[0], CalEffect::Message(m) if m.contains("up to date")));
        // Enter shows the detail; o opens the event in Google.
        assert_eq!(synced.on_key(key(KeyCode::Enter)), Some(vec![]));
        assert!(matches!(synced.dialog, Some(Dialog::Detail(_))));
        assert_eq!(
            synced.on_key(key(KeyCode::Char('o'))),
            Some(vec![CalEffect::OpenLink(
                "https://calendar.google.com/x".into()
            )])
        );
        assert_eq!(
            synced.on_key(key(KeyCode::Char('g'))),
            Some(vec![CalEffect::Sync])
        );
        assert!(synced.syncing);
    }

    #[test]
    fn conflicts_are_resolved_field_by_field() {
        let mut mine = entry(8, SyncState::Conflict, true);
        mine.location = Some("Room 4".into());
        let mut remote = mine.fields();
        remote.title = "Renamed in Google".into();
        remote.location = None;
        let mut c = with_entry(mine.clone());
        c.open_conflict(mine, remote);
        let Some(Dialog::Conflict(choice)) = &c.dialog else {
            panic!("conflict dialog");
        };
        assert_eq!(
            choice.fields,
            [(Field::Title, false), (Field::Location, false)],
            "your version by default"
        );
        c.on_key(key(KeyCode::Char(' ')));
        assert_eq!(
            c.on_key(key(KeyCode::Enter)),
            Some(vec![CalEffect::Resolve(8, vec![Field::Title])])
        );
    }
}
