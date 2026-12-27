//! The filter panel (`f`): combinable filters over any feed, shown only while
//! it is open.
//!
//! Each group lists its options; multi-choice groups start with "Any", which
//! is on when nothing in the group is selected and clears the group when
//! chosen. Everything edits the shared [`FeedQuery`], so quick-filter keys,
//! the palette and the panel always agree.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_core::{DateFilter, FeedQuery, ItemStatus, Kind, Language, Modality, Region, SortOrder};

use crate::input::LineInput;

/// A group of options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Sort,
    Kind,
    Technology,
    Place,
    Modality,
    Language,
    Status,
    Date,
    Source,
}

impl Group {
    pub const ALL: [Self; 9] = [
        Self::Sort,
        Self::Kind,
        Self::Technology,
        Self::Place,
        Self::Modality,
        Self::Language,
        Self::Status,
        Self::Date,
        Self::Source,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sort => "Sort",
            Self::Kind => "Kind",
            Self::Technology => "Tech",
            Self::Place => "Place",
            Self::Modality => "Modality",
            Self::Language => "Language",
            Self::Status => "Status",
            Self::Date => "Date",
            Self::Source => "Source",
        }
    }

    /// Whether choosing one option replaces the previous one.
    pub const fn single(self) -> bool {
        matches!(self, Self::Sort | Self::Date | Self::Language)
    }
}

/// What the panel needs from the configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Context {
    pub home_city: Option<String>,
    /// ISO alpha-2 code.
    pub home_country: Option<String>,
    /// Enabled connector names.
    pub sources: Vec<String>,
    /// Technologies of your GitHub profile, strongest first (empty until
    /// your repositories were analyzed).
    pub stack: Vec<String>,
}

/// Offered in the technology group when your profile names few.
const COMMON_TECHNOLOGIES: [&str; 10] = [
    "Python",
    "JavaScript",
    "TypeScript",
    "Java",
    "Rust",
    "Go",
    "React",
    "Docker",
    "AWS",
    "Kubernetes",
];

/// Technologies listed in the group: yours, then common ones.
const TECHNOLOGY_ROWS: usize = 12;

/// One option of a group.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Choice {
    Any,
    Sort(SortOrder),
    Kind(Kind),
    City(String),
    Country(String),
    Region(Region),
    Modality(Modality),
    /// Follow `profile.language`.
    MyLanguage,
    Language(Language),
    Status(ItemStatus),
    Date(DateFilter),
    /// Opens the custom range input.
    CustomDate,
    Source(String),
    Tech(String),
    /// Opens the input for a technology not listed.
    CustomTech,
    /// Open to candidates from anywhere.
    Worldwide,
}

/// What the panel's input line is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Typing {
    #[default]
    Dates,
    Technology,
}

/// A row as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub on: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilterPanel {
    pub group: usize,
    pub row: usize,
    /// Typing a custom date range (`2026-12-01 2026-12-31`) or a
    /// technology (see `typing`).
    pub custom: Option<LineInput>,
    pub typing: Typing,
    /// Why the last custom range was not accepted.
    pub error: Option<String>,
}

/// Result of a key in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing that changes the results.
    Stay,
    /// The query changed: reload (debounced).
    Changed,
    Close,
}

fn choices(group: Group, ctx: &Context, q: &FeedQuery) -> Vec<Choice> {
    let mut out = if matches!(group, Group::Sort | Group::Language) {
        Vec::new()
    } else {
        vec![Choice::Any]
    };
    match group {
        // Matching your stack needs a profile; without one it would only
        // repeat the relevance order.
        Group::Sort => out.extend(
            SortOrder::ALL
                .into_iter()
                .filter(|s| *s != SortOrder::Technology || !ctx.stack.is_empty())
                .map(Choice::Sort),
        ),
        Group::Kind => out.extend(Kind::ALL.map(Choice::Kind)),
        Group::Technology => {
            let mut names: Vec<String> = Vec::new();
            let listed = ctx
                .stack
                .iter()
                .map(String::as_str)
                .chain(COMMON_TECHNOLOGIES);
            for name in listed {
                if names.len() < TECHNOLOGY_ROWS
                    && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
                {
                    names.push(name.to_owned());
                }
            }
            // What you typed stays listed so it can be turned off.
            for name in &q.technologies {
                if !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
                    names.push(name.clone());
                }
            }
            out.extend(names.into_iter().map(Choice::Tech));
            out.push(Choice::CustomTech);
        }
        Group::Place => {
            if let Some(city) = ctx.home_city.as_deref().filter(|c| !c.trim().is_empty()) {
                out.push(Choice::City(city.trim().to_owned()));
            }
            if let Some(code) = ctx.home_country.as_deref() {
                out.push(Choice::Country(code.to_uppercase()));
            }
            out.push(Choice::Region(Region::LatinAmerica));
            if ctx.home_country.as_deref() != Some("US") {
                out.push(Choice::Country("US".into()));
            }
            out.extend(
                [
                    Region::Europe,
                    Region::Asia,
                    Region::Africa,
                    Region::Oceania,
                ]
                .map(Choice::Region),
            );
        }
        Group::Modality => {
            out.extend(Modality::ALL.map(Choice::Modality));
            out.push(Choice::Worldwide);
        }
        Group::Language => {
            out.push(Choice::MyLanguage);
            out.extend(Language::ALL.map(Choice::Language));
        }
        Group::Status => out.extend(ItemStatus::ALL.map(Choice::Status)),
        Group::Date => {
            out.extend(DateFilter::PRESETS.map(Choice::Date));
            out.push(Choice::CustomDate);
        }
        Group::Source => out.extend(ctx.sources.iter().cloned().map(Choice::Source)),
    }
    out
}

fn label(choice: &Choice, q: &FeedQuery) -> String {
    match choice {
        Choice::Any => "Any".into(),
        Choice::Sort(order) => {
            let mut text = order.label().to_owned();
            if let Some(first) = text.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            text
        }
        Choice::Kind(kind) => kind.label().into(),
        Choice::City(city) => city.clone(),
        Choice::Country(code) => sentri_core::country::name(code).unwrap_or(code).to_owned(),
        Choice::Region(region) => region.label().into(),
        Choice::Modality(Modality::Online) => "Remote".into(),
        Choice::Modality(m) => m.label().into(),
        Choice::MyLanguage => "As in Settings".into(),
        Choice::Language(language) => language.label().into(),
        Choice::Status(status) => status.label().into(),
        Choice::Date(date) => date.label(),
        Choice::CustomDate => match q.date {
            Some(custom @ DateFilter::Custom { .. }) => format!("Custom: {}", custom.label()),
            _ => "Custom…".into(),
        },
        Choice::Source(name) | Choice::Tech(name) => name.clone(),
        Choice::CustomTech => "Other…".into(),
        Choice::Worldwide => "Global (open to anyone)".into(),
    }
}

fn is_on(group: Group, choice: &Choice, q: &FeedQuery) -> bool {
    match choice {
        Choice::Any => active_in(group, q) == 0,
        Choice::Sort(order) => q.sort == *order,
        Choice::Kind(kind) => q.kinds.contains(kind),
        Choice::City(city) => q.cities.iter().any(|c| c.eq_ignore_ascii_case(city)),
        Choice::Country(code) => q.countries.iter().any(|c| c.eq_ignore_ascii_case(code)),
        Choice::Region(region) => q.regions.contains(region),
        Choice::Modality(m) => q.modalities.contains(m),
        Choice::MyLanguage => q.language.is_none(),
        Choice::Language(language) => q.language == Some(*language),
        Choice::Status(status) => q.statuses.contains(status),
        Choice::Date(date) => q.date == Some(*date),
        Choice::CustomDate => matches!(q.date, Some(DateFilter::Custom { .. })),
        Choice::Source(name) => q.source_names.contains(name),
        Choice::Tech(name) => q.technologies.iter().any(|t| t.eq_ignore_ascii_case(name)),
        Choice::CustomTech => false,
        Choice::Worldwide => q.worldwide,
    }
}

/// How many options of `group` are selected (the sort counts when it is not
/// the default).
pub fn active_in(group: Group, q: &FeedQuery) -> usize {
    match group {
        Group::Sort => usize::from(q.sort != SortOrder::Relevance),
        Group::Kind => q.kinds.len(),
        Group::Technology => q.technologies.len(),
        Group::Place => q.cities.len() + q.countries.len() + q.regions.len(),
        Group::Modality => q.modalities.len() + usize::from(q.worldwide),
        Group::Language => usize::from(q.language.is_some()),
        Group::Status => q.statuses.len(),
        Group::Date => usize::from(q.date.is_some()),
        Group::Source => q.source_names.len(),
    }
}

fn clear_group(group: Group, q: &mut FeedQuery) {
    match group {
        Group::Sort => q.sort = SortOrder::Relevance,
        Group::Kind => q.kinds.clear(),
        Group::Technology => q.technologies.clear(),
        Group::Place => {
            q.cities.clear();
            q.countries.clear();
            q.regions.clear();
        }
        Group::Modality => {
            q.modalities.clear();
            q.worldwide = false;
        }
        Group::Language => q.language = None,
        Group::Status => q.statuses.clear(),
        Group::Date => q.date = None,
        Group::Source => q.source_names.clear(),
    }
}

/// Clears every filter (panel, quick filters and search) but keeps the sort.
pub fn clear_all(q: &mut FeedQuery) {
    *q = FeedQuery {
        view: q.view,
        sort: q.sort,
        limit: q.limit,
        ..FeedQuery::default()
    };
}

/// Whether any filter or search narrows the results.
pub fn any_active(q: &FeedQuery) -> bool {
    let cleared = {
        let mut c = q.clone();
        clear_all(&mut c);
        c
    };
    *q != cleared
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if let Some(i) = list.iter().position(|v| *v == value) {
        list.remove(i);
    } else {
        list.push(value);
    }
}

fn apply(group: Group, choice: Choice, q: &mut FeedQuery) {
    match choice {
        Choice::Any => clear_group(group, q),
        Choice::Sort(order) => q.sort = order,
        Choice::Kind(kind) => toggle(&mut q.kinds, kind),
        Choice::Tech(name) => {
            let before = q.technologies.len();
            q.technologies.retain(|t| !t.eq_ignore_ascii_case(&name));
            if q.technologies.len() == before {
                q.technologies.push(name);
            }
        }
        Choice::Worldwide => q.worldwide = !q.worldwide,
        Choice::City(city) => {
            let before = q.cities.len();
            q.cities.retain(|c| !c.eq_ignore_ascii_case(&city));
            if q.cities.len() == before {
                q.cities.push(city);
            }
        }
        Choice::Country(code) => {
            let before = q.countries.len();
            q.countries.retain(|c| !c.eq_ignore_ascii_case(&code));
            if q.countries.len() == before {
                q.countries.push(code);
            }
        }
        Choice::Region(region) => toggle(&mut q.regions, region),
        Choice::Modality(m) => toggle(&mut q.modalities, m),
        Choice::MyLanguage => q.language = None,
        Choice::Language(language) => q.language = Some(language),
        Choice::Status(status) => toggle(&mut q.statuses, status),
        Choice::Date(date) => {
            q.date = (q.date != Some(date)).then_some(date);
        }
        Choice::CustomDate | Choice::CustomTech => {}
        Choice::Source(name) => toggle(&mut q.source_names, name),
    }
}

/// Parses `2026-12-01 2026-12-31`, `2026-12-01..2026-12-31` or one day.
pub fn parse_range(text: &str) -> Result<DateFilter, String> {
    let parts: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',')
        .flat_map(|p| p.split(".."))
        .filter(|p| !p.is_empty())
        .collect();
    let day = |s: &str| {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
            .map_err(|_| format!("{s:?} is not a date (YYYY-MM-DD)"))
    };
    match parts.as_slice() {
        [one] => {
            let d = day(one)?;
            Ok(DateFilter::Custom { from: d, to: d })
        }
        [from, to] => Ok(DateFilter::Custom {
            from: day(from)?,
            to: day(to)?,
        }),
        _ => Err("Type a day or two: 2026-12-01 2026-12-31".into()),
    }
}

impl FilterPanel {
    pub fn group(&self) -> Group {
        Group::ALL[self.group.min(Group::ALL.len() - 1)]
    }

    /// Rows of the current group.
    pub fn rows(&self, q: &FeedQuery, ctx: &Context) -> Vec<Row> {
        let group = self.group();
        choices(group, ctx, q)
            .iter()
            .map(|c| Row {
                label: label(c, q),
                on: is_on(group, c, q),
            })
            .collect()
    }

    pub fn on_key(&mut self, key: KeyEvent, q: &mut FeedQuery, ctx: &Context) -> Outcome {
        if let Some(mut input) = self.custom.take() {
            return match key.code {
                KeyCode::Esc => Outcome::Stay,
                KeyCode::Enter if self.typing == Typing::Technology => {
                    let name = input.value().trim().to_owned();
                    if name.is_empty() {
                        return Outcome::Stay;
                    }
                    if !q.technologies.iter().any(|t| t.eq_ignore_ascii_case(&name)) {
                        q.technologies.push(name);
                    }
                    Outcome::Changed
                }
                KeyCode::Enter => match parse_range(&input.value()) {
                    Ok(range) => {
                        q.date = Some(range);
                        self.error = None;
                        Outcome::Changed
                    }
                    Err(e) => {
                        self.error = Some(e);
                        self.custom = Some(input);
                        Outcome::Stay
                    }
                },
                _ => {
                    input.handle(key);
                    self.custom = Some(input);
                    Outcome::Stay
                }
            };
        }
        let group = self.group();
        let options = choices(group, ctx, q);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'f') => return Outcome::Close,
            KeyCode::Char('j') | KeyCode::Down => {
                self.row = (self.row + 1).min(options.len().saturating_sub(1));
            }
            KeyCode::Char('k') | KeyCode::Up => self.row = self.row.saturating_sub(1),
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Tab => {
                self.group = (self.group + 1) % Group::ALL.len();
                self.row = 0;
            }
            KeyCode::Char('h') | KeyCode::Left | KeyCode::BackTab => {
                self.group = (self.group + Group::ALL.len() - 1) % Group::ALL.len();
                self.row = 0;
            }
            KeyCode::Char(' ') | KeyCode::Enter => {
                let Some(choice) = options.get(self.row).cloned() else {
                    return Outcome::Stay;
                };
                if choice == Choice::CustomDate {
                    let current = match q.date {
                        Some(DateFilter::Custom { from, to }) => format!("{from} {to}"),
                        _ => String::new(),
                    };
                    self.custom = Some(LineInput::with_value(&current));
                    self.typing = Typing::Dates;
                    self.error = None;
                    return Outcome::Stay;
                }
                if choice == Choice::CustomTech {
                    self.custom = Some(LineInput::default());
                    self.typing = Typing::Technology;
                    self.error = None;
                    return Outcome::Stay;
                }
                apply(group, choice, q);
                return Outcome::Changed;
            }
            KeyCode::Char('c') => {
                clear_group(group, q);
                return Outcome::Changed;
            }
            KeyCode::Char('C' | 'X') => {
                clear_all(q);
                return Outcome::Changed;
            }
            _ => {}
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctx() -> Context {
        Context {
            home_city: Some("Cusco".into()),
            home_country: Some("PE".into()),
            sources: vec!["gdg-lima".into(), "remotive".into()],
            stack: vec!["Rust".into(), "PostgreSQL".into()],
        }
    }

    fn open_group(panel: &mut FilterPanel, group: Group) {
        panel.group = Group::ALL.iter().position(|g| *g == group).unwrap();
        panel.row = 0;
    }

    #[test]
    fn options_combine_and_any_clears_the_group() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Place);
        let rows = p.rows(&q, &ctx);
        assert_eq!(
            rows[0],
            Row {
                label: "Any".into(),
                on: true
            }
        );
        assert_eq!(rows[1].label, "Cusco");
        assert_eq!(rows[2].label, "Peru");
        p.on_key(key(KeyCode::Down), &mut q, &ctx);
        assert_eq!(
            p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx),
            Outcome::Changed
        );
        p.on_key(key(KeyCode::Down), &mut q, &ctx);
        p.on_key(key(KeyCode::Down), &mut q, &ctx);
        p.on_key(key(KeyCode::Enter), &mut q, &ctx); // Latin America
        assert_eq!(q.cities, ["Cusco"]);
        assert_eq!(q.regions, [Region::LatinAmerica]);
        assert_eq!(active_in(Group::Place, &q), 2);
        assert!(!p.rows(&q, &ctx)[0].on);
        p.row = 0;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!((q.cities.len(), q.regions.len()), (0, 0));
    }

    #[test]
    fn sort_and_date_are_single_choice() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        assert_eq!(p.group(), Group::Sort);
        p.row = 2;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.sort, SortOrder::ALL[2]);
        open_group(&mut p, Group::Date);
        p.row = 1;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.date, Some(DateFilter::Today));
        p.row = 2;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.date, Some(DateFilter::Next7Days));
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.date, None, "choosing it again clears it");
    }

    #[test]
    fn custom_dates_are_typed_and_validated() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Date);
        p.row = p.rows(&q, &ctx).len() - 1;
        assert_eq!(p.on_key(key(KeyCode::Enter), &mut q, &ctx), Outcome::Stay);
        for c in "2026-12-40".chars() {
            p.on_key(key(KeyCode::Char(c)), &mut q, &ctx);
        }
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert!(p.error.is_some() && p.custom.is_some());
        p.custom = Some(LineInput::with_value("2026-12-31..2026-12-01"));
        assert_eq!(
            p.on_key(key(KeyCode::Enter), &mut q, &ctx),
            Outcome::Changed
        );
        assert!(matches!(q.date, Some(DateFilter::Custom { .. })));
        assert!(
            p.rows(&q, &ctx)
                .last()
                .unwrap()
                .label
                .starts_with("Custom: ")
        );
    }

    #[test]
    fn clear_all_keeps_view_and_sort() {
        let mut q = FeedQuery {
            text: Some("rust".into()),
            sort: SortOrder::Soonest,
            kinds: vec![Kind::Jobs],
            with_travel: true,
            limit: Some(500),
            ..FeedQuery::default()
        };
        assert!(any_active(&q));
        clear_all(&mut q);
        assert!(!any_active(&q));
        assert_eq!(q.sort, SortOrder::Soonest);
        assert_eq!(q.limit, Some(500));
        assert_eq!(q.text, None);
    }

    #[test]
    fn a_language_replaces_the_one_in_settings_until_cleared() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Language);
        let labels: Vec<String> = p.rows(&q, &ctx).into_iter().map(|r| r.label).collect();
        assert_eq!(
            labels,
            ["As in Settings", "Any language", "Spanish", "English"]
        );
        assert!(p.rows(&q, &ctx)[0].on);
        p.row = 2;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.language, Some(Language::Spanish));
        assert!(any_active(&q));
        p.row = 3;
        p.on_key(key(KeyCode::Enter), &mut q, &ctx);
        assert_eq!(q.language, Some(Language::English));
        p.on_key(key(KeyCode::Char('c')), &mut q, &ctx);
        assert_eq!(q.language, None);
    }

    #[test]
    fn sources_and_status_toggle() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Source);
        p.row = 2;
        p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx);
        assert_eq!(q.source_names, ["remotive"]);
        open_group(&mut p, Group::Status);
        p.row = 3;
        p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx);
        assert_eq!(q.statuses, [ItemStatus::Saved]);
        p.on_key(key(KeyCode::Char('c')), &mut q, &ctx);
        assert_eq!(q.statuses, []);
        assert_eq!(p.on_key(key(KeyCode::Esc), &mut q, &ctx), Outcome::Close);
    }

    #[test]
    fn technologies_come_from_your_profile_and_can_be_typed() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Technology);
        let rows = p.rows(&q, &ctx);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(
            &labels[..4],
            ["Any", "Rust", "PostgreSQL", "Python"],
            "yours first"
        );
        assert_eq!(
            labels.iter().filter(|l| **l == "Rust").count(),
            1,
            "no duplicates"
        );
        assert_eq!(labels.last(), Some(&"Other…"));
        p.row = 1;
        assert_eq!(
            p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx),
            Outcome::Changed
        );
        p.row = 2;
        p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx);
        assert_eq!(q.technologies, ["Rust", "PostgreSQL"]);
        // Other…: typed, then listed so it can be turned off.
        p.row = rows.len() - 1;
        assert_eq!(p.on_key(key(KeyCode::Enter), &mut q, &ctx), Outcome::Stay);
        for c in "Elixir".chars() {
            p.on_key(key(KeyCode::Char(c)), &mut q, &ctx);
        }
        assert_eq!(
            p.on_key(key(KeyCode::Enter), &mut q, &ctx),
            Outcome::Changed
        );
        assert_eq!(q.technologies, ["Rust", "PostgreSQL", "Elixir"]);
        assert!(p.rows(&q, &ctx).iter().any(|r| r.label == "Elixir" && r.on));
        assert_eq!(active_in(Group::Technology, &q), 3);
        p.on_key(key(KeyCode::Char('c')), &mut q, &ctx);
        assert_eq!(q.technologies, Vec::<String>::new());
    }

    #[test]
    fn global_is_a_modality_choice_and_technology_sort_needs_a_profile() {
        let (mut p, mut q, ctx) = (FilterPanel::default(), FeedQuery::default(), ctx());
        open_group(&mut p, Group::Modality);
        let rows = p.rows(&q, &ctx);
        p.row = rows
            .iter()
            .position(|r| r.label.starts_with("Global"))
            .unwrap();
        p.on_key(key(KeyCode::Char(' ')), &mut q, &ctx);
        assert!(q.worldwide);
        assert_eq!(active_in(Group::Modality, &q), 1);
        assert!(any_active(&q));
        p.on_key(key(KeyCode::Char('c')), &mut q, &ctx);
        assert!(!q.worldwide);

        open_group(&mut p, Group::Sort);
        let sorts = |ctx: &Context| -> Vec<String> {
            p.rows(&q, ctx).into_iter().map(|r| r.label).collect()
        };
        assert!(sorts(&ctx).contains(&"Technology".to_owned()));
        let without = Context {
            stack: Vec::new(),
            ..ctx.clone()
        };
        assert!(!sorts(&without).contains(&"Technology".to_owned()));
        assert!(sorts(&without).contains(&"Category".to_owned()));
    }

    #[test]
    fn parses_ranges() {
        assert!(parse_range("2026-01-02").is_ok());
        assert!(parse_range("2026-01-02, 2026-01-09").is_ok());
        assert!(parse_range("").is_err());
        assert!(parse_range("a b c").is_err());
    }
}
