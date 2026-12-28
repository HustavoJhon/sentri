//! UI state and pure event handling.
//!
//! `State::on_key` and friends mutate the state and return [`Effect`]s; the
//! runtime executes effects (database, network, browser) and feeds results
//! back through `State::on_msg`. This keeps all behavior testable without a
//! terminal.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::collections::HashMap;
use std::fmt::Write as _;

use sentri_app::{
    AddOutcome, CollectionRun, EditState, HistoryEntry, ImageMode, Insights, Ranked, SourceConfig,
    Stats, Thumbnail,
};
use sentri_core::{
    Action, FeedQuery, FeedView, Flag, InteractionState, Modality, OpportunityId, Profile, Region,
    SortOrder,
};

pub mod calendar;
pub mod calendar_form;
pub mod collect;
pub mod editor;
pub mod filters;
pub mod github;
pub mod github_explore;
pub mod github_oss;
pub mod history;
pub mod onboarding;
pub mod presentation;
pub mod settings;
pub mod sources;
pub mod startup;

use crate::input::LineInput;
use calendar::{CalEffect, CalendarState};
use editor::{EditorOutcome, EditorState};
use history::{HistoryEffect, HistoryState};
use sentri_app::keys::{KeyAction, KeyName, KeySpec};
use settings::{SettingsEffect, SettingsState};
use sources::{SourcesEffect, SourcesState};

/// A navigable page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Dashboard,
    Feed(FeedView),
    Calendar,
    /// GitHub: My Projects (and, later, Open Source and Contributions).
    GitHub,
    Sources,
    Settings,
}

impl Section {
    pub const ALL: [Self; 22] = [
        Self::Dashboard,
        Self::Feed(FeedView::Discover),
        Self::Feed(FeedView::News),
        Self::Feed(FeedView::Jobs),
        Self::Feed(FeedView::Courses),
        Self::Feed(FeedView::Events),
        Self::Feed(FeedView::Hackathons),
        Self::Feed(FeedView::Scholarships),
        Self::Feed(FeedView::Volunteering),
        Self::Feed(FeedView::OpenSource),
        Self::Feed(FeedView::Communities),
        Self::Feed(FeedView::CallForSpeakers),
        Self::Feed(FeedView::Travel),
        // After the numbered sections, so 1…9 and 0 keep their places.
        Self::Feed(FeedView::Recommended),
        Self::Feed(FeedView::Saved),
        Self::Feed(FeedView::Liked),
        Self::Feed(FeedView::Applied),
        Self::Calendar,
        Self::GitHub,
        Self::Feed(FeedView::History),
        Self::Sources,
        Self::Settings,
    ];

    /// Feed views listed in the sidebar (counted for their badges).
    pub fn counted_views() -> Vec<FeedView> {
        Self::ALL
            .iter()
            .filter_map(|s| match s {
                Self::Feed(view) if *view != FeedView::History => Some(*view),
                _ => None,
            })
            .collect()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Feed(view) => view.label(),
            Self::Calendar => "Calendar",
            Self::GitHub => "GitHub",
            Self::Sources => "Sources",
            Self::Settings => "Settings",
        }
    }

    /// Heading the section is listed under; the first ones need none.
    pub const fn group(self) -> Option<&'static str> {
        match self {
            Self::Dashboard | Self::Feed(FeedView::Discover | FeedView::News) => None,
            Self::Calendar
            | Self::Feed(
                FeedView::Recommended | FeedView::Saved | FeedView::Liked | FeedView::Applied,
            ) => Some("For you"),
            Self::GitHub | Self::Feed(FeedView::History) | Self::Sources | Self::Settings => {
                Some("Workspace")
            }
            Self::Feed(_) => Some("Opportunities"),
        }
    }

    /// Single-width Unicode icon (no Nerd Fonts required).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Dashboard => "◆",
            Self::Feed(FeedView::Discover) => "✦",
            Self::Feed(FeedView::News) => "▤",
            Self::Feed(FeedView::Jobs) => "⚒",
            Self::Feed(FeedView::Courses) => "✎",
            Self::Feed(FeedView::Events) => "◷",
            Self::Feed(FeedView::Hackathons) => "⚡",
            Self::Feed(FeedView::Scholarships) => "✪",
            Self::Feed(FeedView::Volunteering) => "♣",
            Self::Feed(FeedView::OpenSource) => "⌥",
            Self::Feed(FeedView::Communities) => "◍",
            Self::Feed(FeedView::CallForSpeakers) => "✐",
            Self::Feed(FeedView::Travel) => "✈",
            Self::Feed(FeedView::Recommended) => "◎",
            Self::Feed(FeedView::Saved) => "★",
            Self::Feed(FeedView::Liked) => "♥",
            Self::Feed(FeedView::Applied) => "✓",
            Self::Calendar => "▦",
            Self::GitHub => "◈",
            Self::Feed(_) => "•",
            Self::Sources => "⇅",
            Self::Settings => "⚙",
        }
    }

    pub const fn view(self) -> Option<FeedView> {
        match self {
            Self::Feed(view) => Some(view),
            _ => None,
        }
    }
}

/// How much each card shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Density {
    Compact,
    #[default]
    Comfortable,
    Detailed,
}

impl Density {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Compact => "compact",
            Self::Comfortable => "comfortable",
            Self::Detailed => "detailed",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Compact => Self::Comfortable,
            Self::Comfortable => Self::Detailed,
            Self::Detailed => Self::Compact,
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "compact" => Some(Self::Compact),
            "comfortable" => Some(Self::Comfortable),
            "detailed" => Some(Self::Detailed),
            _ => None,
        }
    }
}

/// Which pane receives navigation keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    List,
    Detail,
}

/// Quick filters toggled from the keyboard or the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickFilter {
    Free,
    Travel,
    Upcoming,
    Past,
    Eligible,
    Certificate,
    Modality,
    City,
    Country,
    Region,
}

impl QuickFilter {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Travel => "travel",
            Self::Upcoming => "upcoming",
            Self::Past => "past",
            Self::Eligible => "open to my country",
            Self::Certificate => "certificate",
            Self::Modality => "modality",
            Self::City => "city",
            Self::Country => "country",
            Self::Region => "region",
        }
    }
}

/// Commands offered by the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    GoTo(Section),
    Sort(SortOrder),
    Toggle(QuickFilter),
    /// Clears every place filter: the whole world.
    Worldwide,
    /// Only remote opportunities.
    OnlyRemote,
    Search,
    Filters,
    ClearFilters,
    AddLink,
    Collect,
    Reload,
    Help,
    Quit,
}

impl Command {
    pub fn label(self) -> String {
        match self {
            Self::GoTo(section) => format!("Go to {}", section.label()),
            Self::Sort(order) => format!("Sort by {}", order.label()),
            Self::Toggle(filter) => format!("Toggle filter: {}", filter.label()),
            Self::Worldwide => "Show the whole world (clear place filters)".into(),
            Self::OnlyRemote => "Only remote".into(),
            Self::Search => "Search…".into(),
            Self::Filters => "Filters…".into(),
            Self::ClearFilters => "Clear all filters and search".into(),
            Self::AddLink => "Add link…".into(),
            Self::Collect => "Collect from sources now".into(),
            Self::Reload => "Reload".into(),
            Self::Help => "Keyboard shortcuts".into(),
            Self::Quit => "Quit".into(),
        }
    }

    pub fn all() -> Vec<Self> {
        let mut commands: Vec<Self> = vec![
            Self::AddLink,
            Self::Search,
            Self::Filters,
            Self::ClearFilters,
            Self::Collect,
        ];
        commands.extend(Section::ALL.map(Self::GoTo));
        commands.extend(SortOrder::ALL.map(Self::Sort));
        commands.extend([
            Self::Toggle(QuickFilter::Free),
            Self::Toggle(QuickFilter::Travel),
            Self::Toggle(QuickFilter::Upcoming),
            Self::Toggle(QuickFilter::Past),
            Self::Toggle(QuickFilter::Eligible),
            Self::Toggle(QuickFilter::Certificate),
            Self::Toggle(QuickFilter::Modality),
            Self::Toggle(QuickFilter::City),
            Self::Toggle(QuickFilter::Country),
            Self::Toggle(QuickFilter::Region),
            Self::Worldwide,
            Self::OnlyRemote,
            Self::Reload,
            Self::Help,
            Self::Quit,
        ]);
        commands
    }
}

const fn history_effect(effect: HistoryEffect) -> Effect {
    match effect {
        HistoryEffect::LoadActivity => Effect::LoadActivity,
        HistoryEffect::LoadDay(day) => Effect::LoadDay(day),
    }
}

/// Converts a terminal key event into a library-independent key spec.
pub fn key_spec(key: KeyEvent) -> Option<KeySpec> {
    let name = match key.code {
        KeyCode::Char(' ') => KeyName::Space,
        KeyCode::Char(c) => KeyName::Char(if key.modifiers.contains(KeyModifiers::CONTROL) {
            c.to_ascii_lowercase()
        } else {
            c
        }),
        KeyCode::Enter => KeyName::Enter,
        KeyCode::Esc => KeyName::Esc,
        KeyCode::Tab => KeyName::Tab,
        KeyCode::Backspace => KeyName::Backspace,
        KeyCode::F(n) => KeyName::F(n),
        _ => return None,
    };
    Some(KeySpec {
        ctrl: key.modifiers.contains(KeyModifiers::CONTROL),
        alt: key.modifiers.contains(KeyModifiers::ALT),
        key: name,
    })
}

/// Key → action lookup built from the configuration.
pub type KeyMap = std::collections::BTreeMap<KeySpec, KeyAction>;

/// Builds the lookup from `[keys]`; invalid configurations fall back to the
/// defaults (the loader already rejects them).
pub fn keymap(config: &std::collections::BTreeMap<String, String>) -> KeyMap {
    let effective = sentri_app::keys::effective(config)
        .or_else(|_| sentri_app::keys::effective(&std::collections::BTreeMap::new()))
        .unwrap_or_default();
    effective
        .into_iter()
        .map(|(action, spec)| (spec, action))
        .collect()
}

/// Case-insensitive subsequence match ("gtsv" matches "Go to Saved").
pub fn fuzzy_match(needle: &str, haystack: &str) -> bool {
    let mut hay = haystack.chars().flat_map(char::to_lowercase);
    needle
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
        .all(|n| hay.any(|h| h == n))
}

/// Cycles the city filter: all → home city → Lima → Cusco → Arequipa … → all.
/// `Peru (PE)` for a country code.
fn place_label(code: &str) -> String {
    sentri_core::country::name(code).map_or_else(|| code.to_owned(), |n| format!("{n} ({code})"))
}

fn next_city(current: Option<&str>, home: Option<&str>) -> Option<String> {
    let mut cities: Vec<String> = Vec::new();
    for city in home
        .into_iter()
        .chain(["Lima", "Cusco", "Arequipa", "Trujillo", "Piura"])
    {
        if !cities.iter().any(|c| c.eq_ignore_ascii_case(city)) {
            cities.push(city.to_owned());
        }
    }
    match current {
        None => cities.first().cloned(),
        Some(value) => cities
            .iter()
            .position(|c| c.eq_ignore_ascii_case(value))
            .and_then(|i| cities.get(i + 1).cloned()),
    }
}

/// Next value of a cycling filter over `options`: none → first → … → none.
fn next_in<T: Clone + PartialEq>(current: &[T], options: &[T]) -> Vec<T> {
    match current {
        [] => options.first().cloned().into_iter().collect(),
        [value] => options
            .iter()
            .position(|o| o == value)
            .and_then(|i| options.get(i + 1).cloned())
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Countries offered by the country filter: home first, then followed ones.
fn country_options(home: Option<&str>, followed: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for code in home
        .into_iter()
        .chain(followed.iter().map(String::as_str))
        .filter_map(sentri_core::country::normalize_code)
    {
        if !out.iter().any(|c| c == code) {
            out.push(code.to_owned());
        }
    }
    out
}

/// Regions offered by the region filter: home region, followed ones, then
/// the rest of the world.
fn region_options(home: Option<Region>, followed: &[Region]) -> Vec<Region> {
    let mut out: Vec<Region> = Vec::new();
    for region in home
        .into_iter()
        .chain(followed.iter().copied())
        .chain(Region::ALL)
    {
        if !out.contains(&region) {
            out.push(region);
        }
    }
    out
}

/// Modal overlays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Search as you type; `before` is restored by Esc.
    Search {
        input: LineInput,
        before: Option<String>,
    },
    /// The filter panel.
    Filters(filters::FilterPanel),
    Palette {
        input: LineInput,
        selected: usize,
    },
    AddLink(LineInput),
    Help,
    Editor(Box<EditorState>),
    /// Quitting with unsaved settings: asks before discarding them.
    ConfirmQuit,
    /// The selected item's image, as large as the terminal allows.
    ImageViewer {
        url: String,
        title: String,
    },
}

/// Severity of a status-bar message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Success,
    Error,
}

/// Work the runtime must perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Reload the feed for the current section with the current filters,
    /// and the overview (data changed).
    Load,
    /// Reload only the feed (section, filters, sort or search changed).
    LoadFeed,
    /// Answer with [`Msg::Debounced`] after a short pause, so typing or
    /// toggling quickly loads the feed once.
    Debounce(u64),
    /// Refresh counters, charts and source health without reloading the list.
    RefreshOverview,
    Act(OpportunityId, Action),
    AddLink(String),
    OpenUrl(String),
    Collect,
    LoadDetail(OpportunityId),
    LoadImage(String),
    OpenEditor(OpportunityId),
    /// Propose the calendar event of an opportunity (for the form).
    LoadDraft(OpportunityId),
    /// Save what the event form produced; publish only when confirmed.
    SaveEntry {
        target: calendar_form::Target,
        entry: sentri_app::NewEntry,
        date_source: sentri_core::calendar::DateSource,
        publish: bool,
    },
    LoadCalendar(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>),
    CreateEntry(sentri_app::NewEntry),
    DeleteEntry(i64),
    LoadActivity,
    LoadDay(chrono::NaiveDate),
    LoadProfile,
    /// Google Calendar connection and sync state (SQLite and keyring only).
    LoadGoogleStatus,
    /// Read changes from Google Calendar (you pressed g).
    SyncCalendar,
    /// Send an entry to Google Calendar (you confirmed).
    PublishEntry(i64),
    /// Delete an entry in Google Calendar and here (you confirmed).
    DeleteInGoogle(i64),
    /// Keep an entry only in SENTRI.
    UnlinkEntry(i64),
    LoadConflict(i64),
    /// Settle a conflict here (nothing is sent to Google).
    ResolveConflict(i64, Vec<sentri_core::calendar::Field>),
    SaveSettings(Vec<(String, String)>),
    SaveSource {
        original: Option<String>,
        draft: sentri_app::settings::SourceDraft,
    },
    DeleteSource(String),
    ToggleSource(String, bool),
    RefreshSource(String),
    RestoreDefaults,
    /// Write onboarding answers; `finish` completes it.
    SaveOnboarding {
        changes: Vec<(String, String)>,
        backup: bool,
        finish: bool,
    },
    /// Look up a GitHub username typed during onboarding.
    CheckGitHub(String),
    /// Suggest where this computer is (asked with Ctrl-L in onboarding).
    Locate,
    /// Read My Projects from the database (no network).
    LoadGitHub,
    /// Exclude (or include again) a repository or technology, then reload.
    SetGitHubExclusion(sentri_app::ExclusionKind, String, bool),
    /// Sync My Projects if it is enabled and the data is old.
    AutoSyncGitHub,
    /// Sync My Projects now (asked with `r`).
    SyncGitHub,
    /// Read Open Source and Contributions from the database.
    LoadOpenSource,
    /// Sync Open Source and Contributions scopes that are due.
    AutoSyncOpenSource,
    /// Sync one scope now (asked with `r`).
    SyncOpenSource(sentri_app::OssScope),
    /// Write a local choice (follow, ignore, note, save, dismiss).
    SaveOpenSource(github_oss::Change),
    /// Mark onboarding as not done and open the wizard.
    RestartOnboarding,
    SaveEdit {
        id: OpportunityId,
        values: Vec<(sentri_core::Field, String)>,
        reset: Vec<sentri_core::Field>,
        annotations: sentri_core::Annotations,
    },
}

/// Read-only context shown by the dashboard, sources and settings pages.
#[derive(Debug, Clone, Default)]
pub struct Overview {
    pub config: sentri_app::Config,
    pub states: Vec<sentri_app::SourceState>,
    pub stats: Stats,
    pub insights: Insights,
    /// Latest news for the dashboard.
    pub news: Vec<Ranked>,
    /// Items in each feed view, shown next to the sections.
    pub counts: Vec<(FeedView, usize)>,
    pub runs: Vec<CollectionRun>,
    pub sources: Vec<SourceConfig>,
    pub profile: Profile,
    pub config_path: String,
    pub database_path: String,
    /// Technology names of your GitHub profile, strongest first.
    pub technologies: Vec<String>,
}

/// Data shown in Details besides the feed item itself.
#[derive(Debug, Clone)]
pub struct DetailData {
    pub id: OpportunityId,
    pub edit: EditState,
    pub history: Vec<HistoryEntry>,
    pub sightings: Vec<sentri_app::Sighting>,
}

/// An image being loaded or ready to draw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSlot {
    Loading,
    Ready(Thumbnail),
    Failed,
}

/// Interface preferences (from `[ui]` in the configuration).
// Independent on/off preferences, mirrored from the configuration file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct UiPrefs {
    pub images: ImageMode,
    pub indexed_colors: bool,
    pub ascii_icons: bool,
    pub show_sidebar: bool,
    pub show_details: bool,
    pub feed_width: u16,
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self {
            images: ImageMode::Auto,
            indexed_colors: false,
            ascii_icons: false,
            show_sidebar: true,
            show_details: true,
            feed_width: 55,
        }
    }
}

impl UiPrefs {
    pub fn from_config(ui: &sentri_app::UiConfig, indexed_colors: bool) -> Self {
        Self {
            images: ui.images,
            indexed_colors,
            ascii_icons: ui.ascii_icons,
            show_sidebar: ui.show_sidebar,
            show_details: ui.show_details,
            feed_width: ui.feed_width,
        }
    }
}

/// The user's GitHub identity in the sidebar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ProfileState {
    #[default]
    Loading,
    /// No `[github] username` configured.
    NotConfigured,
    Ready(Box<sentri_app::GitHubProfile>, Option<Thumbnail>),
    /// GitHub unreachable or invalid; the message explains why.
    Unavailable(String),
}

/// Decoded images kept in memory (each up to 1024 px on its longest edge).
pub const IMAGES_IN_MEMORY: usize = 16;

/// Results of effects.
#[derive(Debug, Clone)]
pub enum Msg {
    Loaded {
        items: Vec<Ranked>,
        /// Items matching in all (`items` holds at most the page limit).
        total: usize,
    },
    /// The pause asked for by [`Effect::Debounce`] ended.
    Debounced(u64),
    Overview(Box<Overview>),
    Acted(OpportunityId, InteractionState),
    Added(Box<AddOutcome>),
    Info(String),
    /// A collection started; how many sources will run.
    CollectStarted(usize),
    /// One source finished during a collection.
    SourceCollected(sentri_app::CollectReport),
    /// Collection finished; the text summarizes it. Triggers a reload.
    Collected(String),
    Detail(Box<DetailData>),
    Image(String, Option<Thumbnail>),
    EditorReady(OpportunityId, Box<EditState>),
    Calendar(Box<sentri_app::CalendarData>),
    /// Calendar changed; the text describes what happened.
    CalendarChanged(String),
    GoogleStatus(Box<sentri_app::GoogleStatus>),
    /// A calendar action failed; the calendar and its state reload.
    CalendarFailed(String),
    /// An automatic sync ran in the background (`true` when it changed
    /// something), or failed; the calendar refreshes quietly.
    AutoSynced(bool),
    /// The event proposed for an opportunity, to review.
    Draft(OpportunityId, Box<sentri_core::calendar::EventDraft>),
    /// An entry and Google's version of it.
    Conflict(
        Box<sentri_core::CalendarEntry>,
        Box<sentri_core::calendar::EventFields>,
    ),
    Activity(std::collections::BTreeMap<chrono::NaiveDate, sentri_app::DayActivity>),
    DayEntries(chrono::NaiveDate, Vec<sentri_app::DayEntry>),
    Profile(ProfileState),
    SettingsSaved(Box<sentri_app::settings::Saved>),
    /// Sources changed; the text says what happened.
    SourcesSaved(Box<sentri_app::settings::Saved>, String),
    Saved(OpportunityId),
    /// Onboarding answers written; `true` when onboarding finished.
    OnboardingSaved(Box<sentri_app::settings::Saved>, bool),
    /// Onboarding was reset from Settings; the wizard opens.
    OnboardingRestarted(Box<sentri_app::settings::Saved>, Option<String>),
    GitHubChecked(String, sentri_app::Lookup),
    Located(Box<sentri_app::Clues>),
    /// My Projects as stored.
    GitHub(Box<sentri_app::ProjectsView>),
    /// A My Projects sync started in the background.
    GitHubSyncing,
    /// An exclusion changed (the message to show) or failed.
    GitHubExcluded(Result<String, String>),
    /// A My Projects sync ended: a summary or the error.
    GitHubSynced(Result<String, String>),
    /// Open Source and Contributions as stored.
    OpenSource(Box<sentri_app::OpenSourceView>),
    OssSyncing(sentri_app::OssScope),
    OssSynced(sentri_app::OssScope, Result<String, String>),
    /// A local choice was written (a confirmation or the error).
    OssSaved(Result<String, String>),
    /// Public GitHub languages changed: rankings should be refreshed.
    PersonalizationChanged,
    /// An onboarding step could not be written; the wizard shows why.
    OnboardingFailed(String),
    Failed(String),
}

impl Msg {
    /// A whole feed that fits in one page.
    pub fn loaded(items: Vec<Ranked>) -> Self {
        let total = items.len();
        Self::Loaded { items, total }
    }
}

/// Screen areas from the last frame, used for mouse hit-testing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HitAreas {
    pub sidebar: Rect,
    /// Section on each row inside the sidebar; `None` for headings.
    pub sidebar_rows: Vec<Option<usize>>,
    pub list: Rect,
    /// Rows each list item occupies.
    pub item_height: u16,
    pub list_offset: usize,
    /// Whether the last frame showed the details pane.
    pub detail_visible: bool,
}

/// Changes waiting for a pause before the feed reloads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Debounce {
    /// Latest request; older ones are ignored when they answer.
    pub generation: u64,
    /// A change is waiting to reload the feed.
    pub pending: bool,
}

/// Complete UI state.
#[derive(Debug, Clone)]
pub struct State {
    pub section: usize,
    pub focus: Focus,
    pub mode: Mode,
    pub items: Vec<Ranked>,
    /// Items matching the current query in all, beyond the loaded page.
    pub total: usize,
    pub selected: usize,
    pub query: FeedQuery,
    pub debounce: Debounce,
    pub message: Option<(String, Level)>,
    pub loading: bool,
    pub detail_open: bool,
    pub detail_scroll: u16,
    pub hit: HitAreas,
    pub density: Density,
    pub ui: UiPrefs,
    pub cards: presentation::CardPrefs,
    pub dashboard: presentation::DashboardPrefs,
    pub detail: Option<DetailData>,
    pub detail_requested: Option<OpportunityId>,
    pub images: HashMap<String, ImageSlot>,
    /// Ready images, oldest first.
    pub image_order: std::collections::VecDeque<String>,
    /// How images are drawn (graphics protocol or half blocks).
    pub graphics: crate::graphics::Graphics,
    pub overview: Overview,
    pub calendar: CalendarState,
    pub history: HistoryState,
    pub profile: ProfileState,
    pub settings: SettingsState,
    pub sources: SourcesState,
    pub github: github::GitHubState,
    pub keymap: KeyMap,
    /// Running collection, shown in the header and in empty views.
    pub collecting: Option<collect::CollectProgress>,
    pub start: collect::StartCheck,
    /// Sort to restore when leaving a section that set its own order.
    pub auto_sort: Option<SortOrder>,
    /// The Observer awakening shown while SENTRI starts.
    pub startup: Option<startup::Startup>,
    /// First-run (or rerun) setup wizard, drawn over everything else.
    pub onboarding: Option<onboarding::Onboarding>,
    pub quit: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            section: 1,
            focus: Focus::List,
            mode: Mode::Normal,
            items: Vec::new(),
            total: 0,
            selected: 0,
            query: FeedQuery::default(),
            debounce: Debounce::default(),
            message: None,
            loading: false,
            detail_open: false,
            detail_scroll: 0,
            hit: HitAreas::default(),
            density: Density::default(),
            ui: UiPrefs::default(),
            cards: presentation::CardPrefs::default(),
            dashboard: presentation::DashboardPrefs::default(),
            detail: None,
            detail_requested: None,
            images: HashMap::new(),
            image_order: std::collections::VecDeque::new(),
            graphics: crate::graphics::Graphics::default(),
            overview: Overview::default(),
            calendar: CalendarState::default(),
            history: HistoryState::default(),
            profile: ProfileState::default(),
            settings: SettingsState::default(),
            sources: SourcesState::default(),
            github: github::GitHubState::default(),
            keymap: keymap(&std::collections::BTreeMap::new()),
            collecting: None,
            start: collect::StartCheck::Pending,
            auto_sort: None,
            startup: None,
            onboarding: None,
            quit: false,
        }
    }
}

impl State {
    pub const fn current(&self) -> Section {
        Section::ALL[self.section]
    }

    pub fn selected_item(&self) -> Option<&Ranked> {
        self.items.get(self.selected)
    }

    fn selected_id(&self) -> Option<OpportunityId> {
        self.selected_item().map(|r| r.item.id)
    }

    /// Query for the current section, including filters.
    /// Filters kept from the last session: applied as they were, keeping
    /// this session's section, search and page size.
    pub fn restore_filters(&mut self, saved: FeedQuery) {
        self.query = FeedQuery {
            view: self.query.view,
            text: self.query.text.clone(),
            limit: self.query.limit,
            ..saved
        };
        if filters::any_active(&self.query) {
            self.info(
                "Filters from your last session are on · X clears them".to_owned(),
                Level::Info,
            );
        }
    }

    /// The filters to remember: the sort the user chose, not one a section
    /// applied on its own (Call for Speakers sorts by deadline).
    pub fn filters_to_remember(&self) -> FeedQuery {
        let mut query = self.query.clone();
        if let Some(previous) = self.auto_sort {
            query.sort = previous;
        }
        query
    }

    pub fn effective_query(&self) -> FeedQuery {
        let mut query = self.query.clone();
        query.view = match self.current() {
            Section::Feed(view) => view,
            Section::Calendar => {
                query.sort = SortOrder::Deadline;
                query.only_upcoming = true;
                FeedView::Discover
            }
            Section::Dashboard | Section::GitHub | Section::Sources | Section::Settings => {
                FeedView::Discover
            }
        };
        // A search, or a kind filter, from Discover looks everywhere
        // (opportunities and news).
        if query.view == FeedView::Discover && (query.text.is_some() || !query.kinds.is_empty()) {
            query.view = FeedView::All;
        }
        query.limit = Some(500);
        query
    }

    /// Says once, at startup, that the configuration keeps a graphics-capable
    /// terminal on character images (see `Diagnosis::native_hint`).
    pub fn announce_graphics(&mut self) {
        if let Some(hint) = self.graphics.diagnosis().native_hint() {
            self.info(format!("Images: {hint}"), Level::Info);
        }
    }

    fn info(&mut self, text: impl Into<String>, level: Level) {
        self.message = Some((text.into(), level));
    }

    fn natural_order(&self) -> Option<SortOrder> {
        match self.current() {
            Section::Feed(view) => SortOrder::natural(view),
            _ => None,
        }
    }

    fn go_to(&mut self, index: usize) -> Vec<Effect> {
        if index >= Section::ALL.len() || index == self.section {
            return Vec::new();
        }
        let applied = self.natural_order();
        self.section = index;
        self.selected = 0;
        self.detail_open = false;
        self.detail_scroll = 0;
        self.loading = true;
        // Some sections have their own order (Call for Speakers: deadline;
        // Open Source: stars this week) unless the user sorted; it does not
        // follow you to other sections.
        if let Some(previous) = self.auto_sort.take()
            && Some(self.query.sort) == applied
        {
            self.query.sort = previous;
        }
        if let Some(order) = self.natural_order()
            && self.query.sort == SortOrder::Relevance
        {
            self.auto_sort = Some(SortOrder::Relevance);
            self.query.sort = order;
        }
        if self.current() == Section::GitHub {
            // Reads SQLite only; a sync runs in the background if due.
            self.loading = false;
            let mut effects = vec![Effect::LoadGitHub, Effect::LoadOpenSource];
            if !self.github.auto_checked {
                self.github.auto_checked = true;
                effects.push(Effect::AutoSyncGitHub);
            }
            return effects;
        }
        let mut effects = vec![Effect::LoadFeed];
        if self.current() == Section::Calendar {
            effects.push(Effect::LoadGoogleStatus);
            effects.extend(
                self.calendar
                    .reload()
                    .map(|e| self.cal_effect(e))
                    .into_iter()
                    .flatten(),
            );
        }
        if self.current() == Section::Feed(FeedView::History) {
            effects.extend(self.history.open().into_iter().map(history_effect));
        }
        effects
    }

    /// Translates GitHub section requests into runtime effects.
    fn github_request(&mut self, request: github::Request) -> Vec<Effect> {
        match request {
            github::Request::Sync => self.sync_github(),
            github::Request::OpenUrl(url) => vec![Effect::OpenUrl(url)],
            github::Request::Message(text) => {
                self.info(text, Level::Info);
                Vec::new()
            }
            github::Request::Search(link) => {
                // A search from GitHub runs in Discover, everywhere.
                let mut effects = self.go_to(1);
                self.query.text = Some(link.text).filter(|t| !t.is_empty());
                self.query.kinds = link.kinds;
                self.selected = 0;
                effects.retain(|e| *e != Effect::LoadFeed);
                effects.extend(self.refetch());
                effects
            }
            github::Request::OssAutoSync => vec![Effect::AutoSyncOpenSource],
            github::Request::Exclude { kind, key, exclude } => {
                vec![Effect::SetGitHubExclusion(kind, key, exclude)]
            }
            github::Request::Oss(request) => self.oss_request(request),
        }
    }

    fn oss_request(&mut self, request: github_oss::Request) -> Vec<Effect> {
        match request {
            github_oss::Request::Sync(scope) => {
                let oss = &mut self.github.oss;
                let running = match scope {
                    sentri_app::OssScope::Explore => &mut self.github.explore.syncing,
                    sentri_app::OssScope::Projects => &mut oss.syncing_projects,
                    sentri_app::OssScope::Contributions => &mut oss.syncing_issues,
                };
                if *running {
                    self.info("Sync already running…", Level::Info);
                    return Vec::new();
                }
                if self.overview.config.github.username.is_none() {
                    self.info(
                        "Set your GitHub username in Settings to see projects for you",
                        Level::Info,
                    );
                    return Vec::new();
                }
                *running = true;
                self.info("Syncing with GitHub (read-only)…", Level::Info);
                vec![Effect::SyncOpenSource(scope)]
            }
            github_oss::Request::Change(change) => vec![Effect::SaveOpenSource(change)],
            github_oss::Request::OpenUrl(url) => vec![Effect::OpenUrl(url)],
            github_oss::Request::Message(text) => {
                self.info(text, Level::Info);
                Vec::new()
            }
        }
    }

    fn sync_github(&mut self) -> Vec<Effect> {
        if self.github.syncing {
            self.info("GitHub sync already running…", Level::Info);
            return Vec::new();
        }
        if self.overview.config.github.username.is_none() {
            self.info(
                "Set your GitHub username in Settings to see your projects",
                Level::Info,
            );
            return Vec::new();
        }
        self.github.syncing = true;
        self.info("Syncing GitHub…", Level::Info);
        vec![Effect::SyncGitHub]
    }

    /// Progress of a collection.
    fn on_collect_msg(&mut self, msg: Msg) -> Result<Vec<Effect>, Msg> {
        match msg {
            Msg::CollectStarted(total) => {
                if let Some(p) = &mut self.collecting {
                    p.total = total;
                }
            }
            Msg::SourceCollected(report) => {
                let brought_new = self.collecting.as_mut().is_some_and(|p| p.record(&report));
                // Show new items as they arrive.
                if brought_new {
                    return Ok(self.reload());
                }
            }
            Msg::Collected(text) => {
                self.collecting = None;
                self.info(text, Level::Success);
                return Ok(self.reload());
            }
            other => return Err(other),
        }
        Ok(Vec::new())
    }

    /// Messages of the GitHub section.
    fn on_github_msg(&mut self, msg: Msg) -> Result<Vec<Effect>, Msg> {
        match msg {
            Msg::GitHub(view) => self.github.loaded(*view),
            Msg::GitHubExcluded(result) => {
                match result {
                    Ok(text) => self.info(text, Level::Success),
                    Err(error) => self.info(error, Level::Error),
                }
                // Stack, insights, Open Source scores and the feed change.
                return Ok(vec![
                    Effect::LoadGitHub,
                    Effect::LoadOpenSource,
                    Effect::Load,
                ]);
            }
            Msg::GitHubSyncing => self.github.syncing = true,
            Msg::GitHubSynced(result) => {
                self.github.syncing = false;
                match result {
                    Ok(summary) => self.info(format!("GitHub synced · {summary}"), Level::Success),
                    Err(error) => self.info(format!("GitHub sync failed: {error}"), Level::Error),
                }
                return Ok(vec![Effect::LoadGitHub]);
            }
            Msg::OpenSource(view) => self.github.oss_loaded(*view),
            Msg::OssSyncing(scope) => match scope {
                sentri_app::OssScope::Explore => self.github.explore.syncing = true,
                sentri_app::OssScope::Projects => self.github.oss.syncing_projects = true,
                sentri_app::OssScope::Contributions => self.github.oss.syncing_issues = true,
            },
            Msg::OssSynced(scope, result) => {
                let (flag, name) = match scope {
                    sentri_app::OssScope::Explore => (&mut self.github.explore.syncing, "Explore"),
                    sentri_app::OssScope::Projects => {
                        (&mut self.github.oss.syncing_projects, "Open Source")
                    }
                    sentri_app::OssScope::Contributions => {
                        (&mut self.github.oss.syncing_issues, "Contributions")
                    }
                };
                *flag = false;
                match result {
                    Ok(summary) => self.info(format!("{name} synced · {summary}"), Level::Success),
                    Err(error) => self.info(format!("{name} sync failed: {error}"), Level::Error),
                }
                return Ok(vec![Effect::LoadOpenSource]);
            }
            Msg::OssSaved(result) => {
                match result {
                    Ok(text) => self.info(text, Level::Success),
                    Err(error) => self.info(error, Level::Error),
                }
                return Ok(vec![Effect::LoadOpenSource]);
            }
            other => return Err(other),
        }
        Ok(Vec::new())
    }

    /// Calendar results: data, Google state, and the outcome of actions.
    fn on_calendar_msg(&mut self, msg: Msg) -> Vec<Effect> {
        let (text, level) = match msg {
            Msg::Calendar(data) => {
                self.calendar.set_data(*data);
                return Vec::new();
            }
            Msg::GoogleStatus(status) => {
                self.calendar.google = Some(status);
                return Vec::new();
            }
            Msg::Conflict(entry, remote) => {
                self.calendar.open_conflict(*entry, *remote);
                return Vec::new();
            }
            Msg::Draft(id, draft) => {
                self.calendar.open_draft(id, &draft);
                return Vec::new();
            }
            Msg::AutoSynced(changed) => {
                let mut effects = vec![Effect::LoadGoogleStatus];
                if changed {
                    effects.extend(
                        self.calendar
                            .reload()
                            .map(|e| self.cal_effect(e))
                            .unwrap_or_default(),
                    );
                }
                return effects;
            }
            Msg::CalendarChanged(text) => {
                self.detail_requested = None;
                (text, Level::Success)
            }
            Msg::CalendarFailed(text) => (text, Level::Error),
            _ => return Vec::new(),
        };
        self.calendar.syncing = false;
        self.info(text, level);
        let mut effects: Vec<Effect> = self
            .calendar
            .reload()
            .map(|e| self.cal_effect(e))
            .unwrap_or_default();
        effects.push(Effect::LoadGoogleStatus);
        effects
    }

    /// Translates calendar requests into runtime effects.
    fn cal_effect(&mut self, effect: CalEffect) -> Vec<Effect> {
        match effect {
            CalEffect::Load(from, to) => vec![Effect::LoadCalendar(from, to)],
            CalEffect::Create(entry) => vec![Effect::CreateEntry(entry)],
            CalEffect::Save {
                target,
                entry,
                date_source,
                publish,
            } => vec![Effect::SaveEntry {
                target,
                entry,
                date_source,
                publish,
            }],
            CalEffect::LoadDraft(id) => vec![Effect::LoadDraft(id)],
            CalEffect::Delete(id) => vec![Effect::DeleteEntry(id)],
            CalEffect::DeleteInGoogle(id) => vec![Effect::DeleteInGoogle(id)],
            CalEffect::Publish(id) => vec![Effect::PublishEntry(id)],
            CalEffect::Unlink(id) => vec![Effect::UnlinkEntry(id)],
            CalEffect::LoadConflict(id) => vec![Effect::LoadConflict(id)],
            CalEffect::Resolve(id, fields) => vec![Effect::ResolveConflict(id, fields)],
            CalEffect::Sync => vec![Effect::SyncCalendar],
            CalEffect::OpenLink(url) => vec![Effect::OpenUrl(url)],
            CalEffect::Message(text) => {
                self.info(text, Level::Info);
                Vec::new()
            }
            CalEffect::Open(item) => {
                let id = item.id;
                self.items = vec![Ranked {
                    item: *item,
                    relevance: sentri_core::Relevance::default(),
                    stars_week: None,
                }];
                self.selected = 0;
                self.detail_open = true;
                self.focus = Focus::Detail;
                vec![Effect::Act(id, Action::Viewed)]
            }
        }
    }

    fn move_by(&mut self, delta: isize) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.detail_scroll = 0;
    }

    /// Starts a collection unless one is already running.
    fn start_collect(&mut self, first_run: bool) -> Vec<Effect> {
        if self.collecting.is_some() {
            self.info("Already collecting…", Level::Info);
            return Vec::new();
        }
        self.collecting = Some(collect::CollectProgress::started(first_run));
        self.info(
            if first_run {
                "First run: collecting events, jobs and news from your sources…"
            } else {
                "Collecting from enabled sources…"
            },
            Level::Info,
        );
        vec![Effect::Collect]
    }

    /// Decides once, after the first overview, whether to collect on start.
    fn check_start(&mut self) -> Vec<Effect> {
        if self.start == collect::StartCheck::Done {
            return Vec::new();
        }
        self.start = collect::StartCheck::Done;
        match collect::on_start(&self.overview, chrono::Utc::now()) {
            Some(collect::StartReason::Empty) => self.start_collect(true),
            Some(_) => {
                let effects = self.start_collect(false);
                self.info("Refreshing sources in the background…", Level::Info);
                effects
            }
            None => Vec::new(),
        }
    }

    /// Reloads the feed and the dashboard overview, after data changed.
    fn reload(&mut self) -> Vec<Effect> {
        self.loading = true;
        vec![Effect::Load]
    }

    /// Reloads only the feed, after a change of section, filter, sort or
    /// search: the overview's numbers stay the same.
    fn refetch(&mut self) -> Vec<Effect> {
        self.loading = true;
        self.debounce.pending = false;
        vec![Effect::LoadFeed]
    }

    /// Reloads the feed after a short pause; another change during the
    /// pause restarts it.
    fn refetch_soon(&mut self) -> Vec<Effect> {
        self.debounce.generation += 1;
        self.debounce.pending = true;
        vec![Effect::Debounce(self.debounce.generation)]
    }

    /// What the filter panel offers from the configuration.
    pub fn filter_context(&self) -> filters::Context {
        let config = &self.overview.config;
        filters::Context {
            home_city: config.profile.home_city.clone(),
            home_country: config.profile.home_code().map(str::to_owned),
            sources: config
                .sources
                .iter()
                .filter(|s| s.enabled)
                .map(|s| s.name.clone())
                .collect(),
            stack: self.overview.technologies.clone(),
        }
    }

    fn open_filters(&mut self) -> Vec<Effect> {
        if self.current().view().is_none() {
            // Filters apply to lists: start from Discover.
            let effects = self.go_to(1);
            self.mode = Mode::Filters(filters::FilterPanel::default());
            return effects;
        }
        self.mode = Mode::Filters(filters::FilterPanel::default());
        Vec::new()
    }

    fn clear_filters(&mut self) -> Vec<Effect> {
        if !filters::any_active(&self.query) {
            self.info("No filters to clear", Level::Info);
            return Vec::new();
        }
        filters::clear_all(&mut self.query);
        self.info("Filters cleared", Level::Info);
        self.refetch()
    }

    fn on_filters_key(&mut self, mut panel: filters::FilterPanel, key: KeyEvent) -> Vec<Effect> {
        let ctx = self.filter_context();
        match panel.on_key(key, &mut self.query, &ctx) {
            filters::Outcome::Close => {
                self.mode = Mode::Normal;
                if self.debounce.pending {
                    return self.refetch();
                }
                Vec::new()
            }
            filters::Outcome::Stay => {
                self.mode = Mode::Filters(panel);
                Vec::new()
            }
            filters::Outcome::Changed => {
                self.mode = Mode::Filters(panel);
                self.refetch_soon()
            }
        }
    }

    fn toggle_flag(&mut self, flag: Flag) -> Vec<Effect> {
        match self.selected_item() {
            Some(r) => vec![Effect::Act(r.item.id, r.item.state.toggle(flag))],
            None => Vec::new(),
        }
    }

    fn toggle_filter(&mut self, filter: QuickFilter) -> Vec<Effect> {
        let home_city = self
            .overview
            .config
            .profile
            .home_city
            .clone()
            .filter(|city| !city.trim().is_empty());
        let config = &self.overview.config;
        let countries = country_options(config.profile.home_code(), &config.discovery.countries);
        let regions = region_options(
            config.profile.home_code().and_then(Region::of),
            &config.discovery.regions,
        );
        let (slot, detail) = {
            let q = &mut self.query;
            match filter {
                QuickFilter::Free => {
                    q.price = match q.price {
                        Some(sentri_core::PriceFilter::Free) => None,
                        _ => Some(sentri_core::PriceFilter::Free),
                    };
                    (q.price.is_some(), None)
                }
                QuickFilter::Travel => {
                    q.with_travel = !q.with_travel;
                    (q.with_travel, None)
                }
                QuickFilter::Upcoming => {
                    q.only_upcoming = !q.only_upcoming;
                    if q.only_upcoming {
                        q.only_past = false;
                    }
                    (q.only_upcoming, None)
                }
                QuickFilter::Past => {
                    q.only_past = !q.only_past;
                    if q.only_past {
                        q.only_upcoming = false;
                    }
                    (q.only_past, None)
                }
                QuickFilter::Eligible => {
                    q.open_to_country = !q.open_to_country;
                    (q.open_to_country, None)
                }
                QuickFilter::Certificate => {
                    q.with_certificate = !q.with_certificate;
                    (q.with_certificate, None)
                }
                QuickFilter::Modality => {
                    q.modalities = match q.modalities.as_slice() {
                        [] => vec![Modality::Online],
                        [Modality::Online] => vec![Modality::Hybrid],
                        [Modality::Hybrid] => vec![Modality::InPerson],
                        _ => Vec::new(),
                    };
                    let detail = q
                        .modalities
                        .first()
                        .map_or_else(|| "all".to_owned(), |m| m.label().to_lowercase());
                    (!q.modalities.is_empty(), Some(detail))
                }
                QuickFilter::City => {
                    q.location = next_city(q.location.as_deref(), home_city.as_deref());
                    let detail = q.location.clone().unwrap_or_else(|| "all".into());
                    (q.location.is_some(), Some(detail))
                }
                QuickFilter::Country => {
                    q.countries = next_in(&q.countries, &countries);
                    let detail = q
                        .countries
                        .first()
                        .map_or_else(|| "whole world".to_owned(), |c| place_label(c));
                    (!q.countries.is_empty(), Some(detail))
                }
                QuickFilter::Region => {
                    q.regions = next_in(&q.regions, &regions);
                    let detail = q
                        .regions
                        .first()
                        .map_or_else(|| "whole world".to_owned(), |r| r.label().to_owned());
                    (!q.regions.is_empty(), Some(detail))
                }
            }
        };
        let verb = if slot { "on" } else { "off" };
        let message = detail.map_or_else(
            || format!("Filter {}: {verb}", filter.label()),
            |detail| format!("Filter {}: {verb} ({detail})", filter.label()),
        );
        self.info(message, Level::Info);
        self.selected = 0;
        self.refetch()
    }

    fn cycle_sort(&mut self) -> Vec<Effect> {
        self.query.sort = self.query.sort.next();
        self.refetch()
    }

    fn open_detail(&mut self) -> Vec<Effect> {
        let Some(id) = self.selected_id() else {
            return Vec::new();
        };
        self.detail_open = true;
        self.focus = Focus::Detail;
        self.detail_scroll = 0;
        vec![Effect::Act(id, Action::Viewed)]
    }

    pub fn run_command(&mut self, command: Command) -> Vec<Effect> {
        self.mode = Mode::Normal;
        match command {
            Command::GoTo(section) => {
                let index = Section::ALL.iter().position(|s| *s == section);
                index.map(|i| self.go_to(i)).unwrap_or_default()
            }
            Command::Sort(order) => {
                self.query.sort = order;
                self.refetch()
            }
            Command::Toggle(filter) => self.toggle_filter(filter),
            Command::Worldwide => {
                let q = &mut self.query;
                q.countries.clear();
                q.regions.clear();
                q.location = None;
                q.open_to_country = false;
                self.info("Showing the whole world", Level::Info);
                self.selected = 0;
                self.refetch()
            }
            Command::OnlyRemote => {
                self.query.modalities = vec![Modality::Online];
                self.info("Filter modality: on (remote)", Level::Info);
                self.selected = 0;
                self.refetch()
            }
            Command::Search => {
                // Searching from a page without a list starts at Discover.
                let effects = if self.current().view().is_none() {
                    self.go_to(1)
                } else {
                    Vec::new()
                };
                self.mode = Mode::Search {
                    input: LineInput::with_value(self.query.text.as_deref().unwrap_or_default()),
                    before: self.query.text.clone(),
                };
                effects
            }
            Command::Filters => self.open_filters(),
            Command::ClearFilters => self.clear_filters(),
            Command::AddLink => {
                self.mode = Mode::AddLink(LineInput::default());
                Vec::new()
            }
            Command::Collect => self.start_collect(false),
            Command::Reload => self.reload(),
            Command::Help => {
                self.mode = Mode::Help;
                Vec::new()
            }
            Command::Quit => {
                if self.settings.is_dirty() {
                    self.mode = Mode::ConfirmQuit;
                } else {
                    self.quit = true;
                }
                Vec::new()
            }
        }
    }

    /// Palette entries matching the current palette input.
    pub fn palette_matches(&self) -> Vec<Command> {
        let Mode::Palette { input, .. } = &self.mode else {
            return Vec::new();
        };
        let needle = input.value();
        Command::all()
            .into_iter()
            .filter(|c| fuzzy_match(&needle, &c.label()))
            .collect()
    }

    /// `y`/`q` quits without saving, `s` opens Settings to save, anything
    /// else keeps working.
    fn on_confirm_quit_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        self.mode = Mode::Normal;
        match key.code {
            KeyCode::Char('y' | 'q') => self.quit = true,
            KeyCode::Char('s') => {
                if let Some(index) = Section::ALL.iter().position(|s| *s == Section::Settings) {
                    return self.go_to(index);
                }
            }
            _ => {}
        }
        Vec::new()
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        // Any key acknowledges the previous message.
        self.message = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return Vec::new();
        }
        if self.splash_visible() {
            // Skipping the splash never cancels the work behind it.
            if let Some(startup) = &mut self.startup {
                startup.dismiss();
            }
            return Vec::new();
        }
        if let Some(wizard) = &mut self.onboarding {
            let requests = wizard.on_key(key);
            return self.onboarding_requests(requests);
        }
        if self.calendar.form.is_some() {
            // The event form is on top of everything until saved or closed.
            let effects = self.calendar.on_form_key(key);
            return effects
                .into_iter()
                .flat_map(|e| self.cal_effect(e))
                .collect();
        }
        match self.mode.clone() {
            Mode::Normal => self.on_normal_key(key),
            Mode::Help => {
                self.mode = Mode::Normal;
                Vec::new()
            }
            Mode::ConfirmQuit => self.on_confirm_quit_key(key),
            Mode::ImageViewer { .. } => {
                // The viewer closes back to where it was opened; other keys
                // are ignored so nothing changes behind it.
                if matches!(
                    key.code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Backspace | KeyCode::Char('q' | 'z')
                ) || key_spec(key).and_then(|k| self.keymap.get(&k))
                    == Some(&KeyAction::ViewImage)
                {
                    self.mode = Mode::Normal;
                }
                Vec::new()
            }
            Mode::Search { input, before } => self.on_search_key(input, before, key),
            Mode::Filters(panel) => self.on_filters_key(panel, key),
            Mode::AddLink(input) => self.on_add_key(input, key),
            Mode::Palette { input, selected } => self.on_palette_key(input, selected, key),
            Mode::Editor(mut editor) => match editor.on_key(key) {
                EditorOutcome::Continue => {
                    self.mode = Mode::Editor(editor);
                    Vec::new()
                }
                EditorOutcome::Close => {
                    self.mode = Mode::Normal;
                    Vec::new()
                }
                EditorOutcome::Save {
                    id,
                    values,
                    reset,
                    annotations,
                } => {
                    self.mode = Mode::Normal;
                    self.info("Saving…", Level::Info);
                    vec![Effect::SaveEdit {
                        id,
                        values,
                        reset,
                        annotations,
                    }]
                }
            },
        }
    }

    /// Search as you type: each change reloads the feed after a pause;
    /// Enter keeps the text, Esc restores what was there before.
    fn on_search_key(
        &mut self,
        mut input: LineInput,
        before: Option<String>,
        key: KeyEvent,
    ) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                if self.query.text != before || self.debounce.pending {
                    self.query.text = before;
                    return self.refetch();
                }
                Vec::new()
            }
            KeyCode::Enter => {
                self.mode = Mode::Normal;
                if self.debounce.pending {
                    return self.refetch();
                }
                Vec::new()
            }
            _ => {
                input.handle(key);
                let text = input.value().trim().to_owned();
                let text = (!text.is_empty()).then_some(text);
                self.mode = Mode::Search { input, before };
                if text == self.query.text {
                    return Vec::new();
                }
                self.query.text = text;
                self.selected = 0;
                self.refetch_soon()
            }
        }
    }

    fn on_add_key(&mut self, mut input: LineInput, key: KeyEvent) -> Vec<Effect> {
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                Vec::new()
            }
            KeyCode::Enter if !input.value().trim().is_empty() => {
                self.mode = Mode::Normal;
                self.loading = true;
                self.info("Fetching link…", Level::Info);
                vec![Effect::AddLink(input.value().trim().to_owned())]
            }
            _ => {
                input.handle(key);
                self.mode = Mode::AddLink(input);
                Vec::new()
            }
        }
    }

    fn on_palette_key(
        &mut self,
        mut input: LineInput,
        selected: usize,
        key: KeyEvent,
    ) -> Vec<Effect> {
        let matches = self.palette_matches();
        match key.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                Vec::new()
            }
            KeyCode::Enter => match matches.get(selected) {
                Some(command) => self.run_command(*command),
                None => Vec::new(),
            },
            KeyCode::Down | KeyCode::Tab => {
                let next = (selected + 1).min(matches.len().saturating_sub(1));
                self.mode = Mode::Palette {
                    input,
                    selected: next,
                };
                Vec::new()
            }
            KeyCode::Up | KeyCode::BackTab => {
                self.mode = Mode::Palette {
                    input,
                    selected: selected.saturating_sub(1),
                };
                Vec::new()
            }
            _ => {
                input.handle(key);
                self.mode = Mode::Palette { input, selected: 0 };
                Vec::new()
            }
        }
    }

    fn on_normal_key(&mut self, key: KeyEvent) -> Vec<Effect> {
        if let Some(effects) = self.on_section_key(key) {
            return effects;
        }
        if let Some(effects) = self.on_item_key(key) {
            return effects;
        }
        match key.code {
            // Fixed alias for the palette (a remapped key above wins).
            KeyCode::Char('p') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.run_action(KeyAction::Palette);
            }
            KeyCode::Tab | KeyCode::Char(']') => {
                return self.go_to((self.section + 1) % Section::ALL.len());
            }
            KeyCode::BackTab | KeyCode::Char('[') => {
                let len = Section::ALL.len();
                return self.go_to((self.section + len - 1) % len);
            }
            KeyCode::Char(c @ '1'..='9') => {
                return self.go_to(usize::from(c as u8 - b'1'));
            }
            KeyCode::Char('0') => return self.go_to(9),
            KeyCode::Left => {
                self.focus = match self.focus {
                    Focus::Detail => Focus::List,
                    _ => Focus::Sidebar,
                };
            }
            KeyCode::Right => {
                self.focus = match self.focus {
                    Focus::Sidebar => Focus::List,
                    _ => Focus::Detail,
                };
            }
            KeyCode::Esc => {
                if self.detail_open {
                    self.detail_open = false;
                    self.focus = Focus::List;
                } else if self.query.text.take().is_some() {
                    return self.refetch();
                }
            }
            KeyCode::Char('j') | KeyCode::Down => return self.on_vertical(1),
            KeyCode::Char('k') | KeyCode::Up => return self.on_vertical(-1),
            KeyCode::PageDown => return self.on_vertical(10),
            KeyCode::PageUp => return self.on_vertical(-10),
            KeyCode::Char('g') | KeyCode::Home => self.selected = 0,
            KeyCode::Char('G') | KeyCode::End => self.selected = self.items.len().saturating_sub(1),
            KeyCode::Enter => {
                if self.focus == Focus::Sidebar {
                    self.focus = Focus::List;
                    return Vec::new();
                }
                return self.open_detail();
            }
            _ => {}
        }
        Vec::new()
    }

    /// Keys owned by the current section (calendar, settings, history).
    fn on_section_key(&mut self, key: KeyEvent) -> Option<Vec<Effect>> {
        if self.current() == Section::GitHub {
            let action = key_spec(key).and_then(|k| self.keymap.get(&k).copied());
            let requests = self.github.on_key(key, action)?;
            return Some(
                requests
                    .into_iter()
                    .flat_map(|r| self.github_request(r))
                    .collect(),
            );
        }
        if self.current() == Section::Calendar
            && !self.detail_open
            && let Some(effects) = self.calendar.on_key(key)
        {
            return Some(
                effects
                    .into_iter()
                    .flat_map(|e| self.cal_effect(e))
                    .collect(),
            );
        }
        if self.current() == Section::Settings
            && let Some(effects) = self.settings.on_key(key)
        {
            return Some(
                effects
                    .into_iter()
                    .filter_map(|e| match e {
                        SettingsEffect::Save(changes) => Some(Effect::SaveSettings(changes)),
                        SettingsEffect::RestoreDefaults => Some(Effect::RestoreDefaults),
                        SettingsEffect::RestartOnboarding => Some(Effect::RestartOnboarding),
                        SettingsEffect::Message(text) => {
                            self.info(text, Level::Info);
                            None
                        }
                    })
                    .collect(),
            );
        }
        if self.current() == Section::Sources
            && let Some(effects) = self.sources.on_key(key, &self.overview.config.sources)
        {
            return Some(
                effects
                    .into_iter()
                    .filter_map(|e| match e {
                        SourcesEffect::Save { original, draft } => {
                            self.info("Testing the source…", Level::Info);
                            Some(Effect::SaveSource { original, draft })
                        }
                        SourcesEffect::Delete(name) => Some(Effect::DeleteSource(name)),
                        SourcesEffect::Toggle { name, enabled } => {
                            Some(Effect::ToggleSource(name, enabled))
                        }
                        SourcesEffect::Refresh(name) => {
                            self.info(format!("Refreshing {name}…"), Level::Info);
                            Some(Effect::RefreshSource(name))
                        }
                        SourcesEffect::Message(text) => {
                            self.info(text, Level::Info);
                            None
                        }
                    })
                    .collect(),
            );
        }
        if self.current() == Section::Feed(FeedView::History)
            && let Some(effects) = self.history.on_key(key)
        {
            return Some(effects.into_iter().map(history_effect).collect());
        }
        None
    }

    /// Keys that act on the selected item.
    fn on_item_key(&mut self, key: KeyEvent) -> Option<Vec<Effect>> {
        let action = self.keymap.get(&key_spec(key)?).copied()?;
        Some(self.run_action(action))
    }

    /// Runs a remappable action (see `sentri_app::keys`).
    fn run_action(&mut self, action: KeyAction) -> Vec<Effect> {
        let selected = |s: &Self, make: fn(&Ranked) -> Effect| {
            s.selected_item().map(|r| vec![make(r)]).unwrap_or_default()
        };
        match action {
            KeyAction::Like => self.toggle_flag(Flag::Liked),
            KeyAction::Save => self.toggle_flag(Flag::Saved),
            KeyAction::Dismiss => self.toggle_flag(Flag::Dismissed),
            KeyAction::Interesting => self.toggle_flag(Flag::Interesting),
            KeyAction::Applied => self.toggle_flag(Flag::Applied),
            KeyAction::Enrolled => self.toggle_flag(Flag::Enrolled),
            KeyAction::Completed => self.toggle_flag(Flag::Completed),
            KeyAction::Schedule => selected(self, |r| Effect::LoadDraft(r.item.id)),
            KeyAction::Edit => selected(self, |r| Effect::OpenEditor(r.item.id)),
            KeyAction::Open => selected(self, |r| {
                Effect::OpenUrl(r.item.opportunity.original_url.clone())
            }),
            KeyAction::ViewImage => self.open_image_viewer(),
            KeyAction::AddLink => self.run_command(Command::AddLink),
            KeyAction::Search => self.run_command(Command::Search),
            KeyAction::Palette => {
                self.mode = Mode::Palette {
                    input: LineInput::default(),
                    selected: 0,
                };
                Vec::new()
            }
            KeyAction::Density => {
                self.density = self.density.next();
                self.info(format!("Density: {}", self.density.label()), Level::Info);
                Vec::new()
            }
            KeyAction::Sort => self.cycle_sort(),
            KeyAction::Collect => self.run_command(Command::Collect),
            KeyAction::Reload => self.reload(),
            KeyAction::Help => self.run_command(Command::Help),
            KeyAction::Quit => self.run_command(Command::Quit),
            KeyAction::FilterFree => self.toggle_filter(QuickFilter::Free),
            KeyAction::FilterTravel => self.toggle_filter(QuickFilter::Travel),
            KeyAction::FilterUpcoming => self.toggle_filter(QuickFilter::Upcoming),
            KeyAction::FilterPast => self.toggle_filter(QuickFilter::Past),
            KeyAction::FilterEligible => self.toggle_filter(QuickFilter::Eligible),
            KeyAction::FilterCertificate => self.toggle_filter(QuickFilter::Certificate),
            KeyAction::FilterModality => self.toggle_filter(QuickFilter::Modality),
            KeyAction::FilterCity => self.toggle_filter(QuickFilter::City),
            KeyAction::FilterCountry => self.toggle_filter(QuickFilter::Country),
            KeyAction::FilterRegion => self.toggle_filter(QuickFilter::Region),
            KeyAction::Filters => self.run_command(Command::Filters),
            KeyAction::ClearFilters => self.run_command(Command::ClearFilters),
        }
    }

    fn on_vertical(&mut self, delta: isize) -> Vec<Effect> {
        match self.focus {
            Focus::Sidebar => {
                let len = Section::ALL.len();
                let target = self.section.saturating_add_signed(delta).min(len - 1);
                self.go_to(target)
            }
            Focus::Detail if self.detail_open => {
                self.detail_scroll = self
                    .detail_scroll
                    .saturating_add_signed(i16::try_from(delta).unwrap_or(0));
                Vec::new()
            }
            Focus::List | Focus::Detail => {
                self.move_by(delta);
                Vec::new()
            }
        }
    }

    pub fn on_mouse(&mut self, mouse: MouseEvent) -> Vec<Effect> {
        let at = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollDown => self.move_by(1),
            MouseEventKind::ScrollUp => self.move_by(-1),
            MouseEventKind::Down(_) if self.hit.sidebar.contains(at) => {
                let row = usize::from(at.y.saturating_sub(self.hit.sidebar.y + 1));
                self.focus = Focus::Sidebar;
                let section = self.hit.sidebar_rows.get(row).copied().flatten();
                return section.map_or_else(Vec::new, |i| self.go_to(i));
            }
            MouseEventKind::Down(_) if self.hit.list.contains(at) => {
                let height = self.hit.item_height.max(1);
                let row = usize::from((at.y.saturating_sub(self.hit.list.y + 1)) / height);
                let index = self.hit.list_offset + row;
                self.focus = Focus::List;
                if index == self.selected {
                    return self.open_detail();
                }
                if index < self.items.len() {
                    self.selected = index;
                    self.detail_scroll = 0;
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn on_added(&mut self, outcome: AddOutcome) -> Vec<Effect> {
        match outcome {
            AddOutcome::Added { item, warnings } => {
                let mut text = format!("Added #{}: {}", item.id, item.opportunity.title);
                if let Some(first) = warnings.first() {
                    text.push_str(" — ");
                    text.push_str(first);
                }
                let level = if warnings.is_empty() {
                    Level::Success
                } else {
                    Level::Info
                };
                self.info(text, level);
                self.reload()
            }
            AddOutcome::Duplicate(item) => {
                self.loading = false;
                self.info(
                    format!(
                        "Already in SENTRI as #{}: {}",
                        item.id, item.opportunity.title
                    ),
                    Level::Info,
                );
                Vec::new()
            }
        }
    }

    /// Background loads the current screen needs (details, images). Each is
    /// requested once; results arrive as messages.
    pub fn pending(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        let visible = self.hit.detail_visible || self.detail_open;
        let Some(item) = self.selected_item() else {
            return effects;
        };
        let id = item.item.id;
        let o = &item.item.opportunity;
        let urls: Vec<String> = [o.image_url.clone(), o.author.avatar_url.clone()]
            .into_iter()
            .flatten()
            .collect();
        if !visible {
            return effects;
        }
        if self.detail_requested != Some(id) {
            self.detail_requested = Some(id);
            effects.push(Effect::LoadDetail(id));
        }
        if self.ui.images != ImageMode::Off {
            for url in urls {
                if !self.images.contains_key(&url) {
                    self.images.insert(url.clone(), ImageSlot::Loading);
                    effects.push(Effect::LoadImage(url));
                }
            }
        }
        effects
    }

    /// Opens the image viewer for the selected item, or says why it cannot.
    fn open_image_viewer(&mut self) -> Vec<Effect> {
        let Some(item) = self.selected_item() else {
            return Vec::new();
        };
        let o = &item.item.opportunity;
        let title = o.title.clone();
        let Some(url) = o.image_url.clone().or_else(|| o.author.avatar_url.clone()) else {
            self.info("This item has no image.", Level::Info);
            return Vec::new();
        };
        if self.ui.images == ImageMode::Off {
            self.info("Images are off (Settings → Images).", Level::Info);
            return Vec::new();
        }
        match self.images.get(&url) {
            Some(ImageSlot::Ready(_)) => {
                self.mode = Mode::ImageViewer { url, title };
                Vec::new()
            }
            Some(ImageSlot::Loading) => {
                self.info("The image is still loading.", Level::Info);
                Vec::new()
            }
            Some(ImageSlot::Failed) => {
                self.info("This image could not be loaded.", Level::Error);
                Vec::new()
            }
            None => {
                self.images.insert(url.clone(), ImageSlot::Loading);
                self.info("Loading image… press z again when it appears.", Level::Info);
                vec![Effect::LoadImage(url)]
            }
        }
    }

    /// Details for the selected item, if already loaded.
    pub fn detail_for_selected(&self) -> Option<&DetailData> {
        let id = self.selected_item()?.item.id;
        self.detail.as_ref().filter(|d| d.id == id)
    }

    /// Keeps a decoded image, forgetting the oldest ones beyond
    /// [`IMAGES_IN_MEMORY`] (they reload from the disk cache if needed).
    fn store_image(&mut self, url: String, thumb: Option<Thumbnail>) {
        let Some(thumb) = thumb else {
            self.images.insert(url, ImageSlot::Failed);
            return;
        };
        self.images.insert(url.clone(), ImageSlot::Ready(thumb));
        self.image_order.retain(|u| *u != url);
        self.image_order.push_back(url);
        while self.image_order.len() > IMAGES_IN_MEMORY {
            if let Some(old) = self.image_order.pop_front() {
                self.images.remove(&old);
            }
        }
    }

    pub fn image(&self, url: Option<&str>) -> Option<&Thumbnail> {
        match self.images.get(url?) {
            Some(ImageSlot::Ready(thumb)) => Some(thumb),
            _ => None,
        }
    }

    fn on_settings_saved(&mut self, saved: sentri_app::settings::Saved) {
        let needs_restart: Vec<String> = self
            .settings
            .rows
            .iter()
            .filter(|r| r.changed() && !r.live)
            .map(|r| r.label.clone())
            .collect();
        let ui = &saved.config.ui;
        self.ui = UiPrefs::from_config(ui, self.ui.indexed_colors);
        self.cards = presentation::CardPrefs::from_config(&saved.config.cards);
        self.dashboard = presentation::DashboardPrefs::from_config(&saved.config.dashboard);
        if let Some(density) = Density::from_name(&ui.density) {
            self.density = density;
        }
        self.calendar.sunday_first = saved.config.calendar.week_start == "sunday";
        self.calendar.zone = saved
            .config
            .profile
            .timezone
            .clone()
            .filter(|z| !z.is_empty())
            .or_else(sentri_app::timezone::detect);
        self.keymap = keymap(&saved.config.keys);
        let selected = self.settings.selected;
        self.settings = SettingsState::from_config(&saved.config);
        self.settings.selected = selected.min(self.settings.rows.len().saturating_sub(1));
        self.overview.config = saved.config;
        let mut text = String::from("Settings saved");
        if let Some(backup) = saved.backup {
            let _ = write!(text, " · backup {}", backup.display());
        }
        if !needs_restart.is_empty() {
            let _ = write!(text, " · restart to apply: {}", needs_restart.join(", "));
        }
        self.info(text, Level::Success);
    }

    /// Whether the Observer awakening covers the screen right now.
    pub fn splash_visible(&self) -> bool {
        self.startup
            .as_ref()
            .is_some_and(|s| s.visible(std::time::Instant::now()))
    }

    /// Splash timer: animation frames and grace periods; it also turns the
    /// Observer on the onboarding Welcome page.
    pub fn on_timer(&mut self) {
        if let Some(startup) = &mut self.startup {
            startup.on_timer(std::time::Instant::now());
        }
        if self.welcome_animated()
            && let Some(wizard) = &mut self.onboarding
        {
            wizard.tick = wizard.tick.wrapping_add(1);
        }
    }

    /// Whether the startup animation is on (off in static mode, CI, or when
    /// disabled in the configuration).
    pub fn motion(&self) -> bool {
        self.startup
            .as_ref()
            .is_some_and(startup::Startup::animated)
    }

    /// The onboarding Welcome page is on screen and animates.
    fn welcome_animated(&self) -> bool {
        self.motion()
            && !self.splash_visible()
            && self
                .onboarding
                .as_ref()
                .is_some_and(|w| w.page == onboarding::Page::Welcome)
    }

    /// How long the event loop may sleep before the next frame, given
    /// whether the frame just drawn was the splash. `None` waits for input.
    pub fn wake_interval(&self, splash_drawn: bool) -> Option<std::time::Duration> {
        if splash_drawn {
            // One more wake-up even if the splash just expired, so the next
            // screen replaces it.
            self.startup.as_ref().map(startup::Startup::interval)
        } else if self.welcome_animated() {
            Some(startup::FRAME)
        } else {
            None
        }
    }

    /// Marks startup steps from the messages that complete them.
    fn observe_startup(&mut self, msg: &Msg) {
        use startup::{Status, Step};
        let Some(s) = &mut self.startup else {
            return;
        };
        let now = std::time::Instant::now();
        match msg {
            Msg::Overview(o) => {
                // Health first, so "all systems ready" stays the last line.
                if s.status(Step::Sources).is_pending() {
                    log_source_health(s, o, now);
                }
                let enabled = o.config.sources.iter().filter(|s| s.enabled).count();
                let total = o.config.sources.len();
                s.resolve(
                    Step::Sources,
                    Status::Done(format!("{enabled} of {total} sources enabled")),
                    now,
                );
            }
            Msg::Profile(p) => {
                if let ProfileState::Ready(profile, _) = p
                    && s.status(Step::Profile).is_pending()
                {
                    s.log(
                        now,
                        startup::Level::Info,
                        "github",
                        format!(
                            "@{} · {} public repos · {} followers",
                            profile.login, profile.public_repos, profile.followers
                        ),
                    );
                }
                let status = match p {
                    ProfileState::Ready(profile, _) => Status::Done(format!("@{}", profile.login)),
                    ProfileState::NotConfigured => {
                        Status::Done("local profile · no GitHub user".into())
                    }
                    ProfileState::Unavailable(_) => {
                        Status::Background("GitHub unavailable · using local profile".into())
                    }
                    ProfileState::Loading => return,
                };
                s.resolve(Step::Profile, status, now);
            }
            Msg::Loaded { items, .. } => s.resolve(
                Step::Dashboard,
                Status::Done(format!("{} opportunities ranked", items.len())),
                now,
            ),
            Msg::Failed(text) if s.status(Step::Dashboard).is_pending() => {
                s.resolve(Step::Dashboard, Status::Failed(text.clone()), now);
            }
            _ => {}
        }
    }

    fn onboarding_requests(&mut self, requests: Vec<onboarding::Request>) -> Vec<Effect> {
        let mut effects = Vec::new();
        for request in requests {
            match request {
                onboarding::Request::Save {
                    changes,
                    backup,
                    finish,
                } => effects.push(Effect::SaveOnboarding {
                    changes,
                    backup,
                    finish,
                }),
                onboarding::Request::CheckGitHub(name) => effects.push(Effect::CheckGitHub(name)),
                onboarding::Request::Locate => effects.push(Effect::Locate),
                onboarding::Request::Close => {
                    self.onboarding = None;
                    self.info(
                        "Setup skipped for now: it opens again next start (or O in Settings)",
                        Level::Info,
                    );
                }
            }
        }
        effects
    }

    /// Applies a configuration written by onboarding.
    fn on_onboarding_saved(
        &mut self,
        saved: sentri_app::settings::Saved,
        finished: bool,
    ) -> Vec<Effect> {
        if !self.settings.is_dirty() {
            self.settings = SettingsState::from_config(&saved.config);
        }
        self.overview.profile = saved.config.profile.clone();
        self.overview.config = saved.config;
        if !finished {
            return Vec::new();
        }
        self.onboarding = None;
        self.info(
            "Profile saved · your dashboard is now personalized (edit it any time in Settings)",
            Level::Success,
        );
        self.profile = ProfileState::Loading;
        self.loading = true;
        vec![Effect::Load, Effect::LoadProfile]
    }

    /// Onboarding messages; anything else is handed back.
    fn on_setup_msg(&mut self, msg: Msg) -> Result<Vec<Effect>, Msg> {
        match msg {
            Msg::OnboardingSaved(saved, finished) => {
                return Ok(self.on_onboarding_saved(*saved, finished));
            }
            Msg::OnboardingRestarted(saved, zone) => {
                self.onboarding = Some(onboarding::Onboarding::from_config(&saved.config, zone));
                self.on_onboarding_saved(*saved, false);
            }
            Msg::GitHubChecked(name, lookup) => {
                if let Some(w) = &mut self.onboarding
                    && w.check == onboarding::GitHubCheck::Checking(name.clone())
                {
                    w.check = onboarding::GitHubCheck::Checked(name, lookup);
                }
            }
            Msg::Located(clues) => {
                if let Some(w) = &mut self.onboarding {
                    w.located(&clues);
                }
            }
            Msg::PersonalizationChanged => return Ok(self.refetch()),
            Msg::OnboardingFailed(text) => match &mut self.onboarding {
                Some(w) => {
                    w.save_failed();
                    w.error = Some(text);
                }
                None => self.info(text, Level::Error),
            },
            other => return Err(other),
        }
        Ok(Vec::new())
    }

    pub fn on_msg(&mut self, msg: Msg) -> Vec<Effect> {
        self.observe_startup(&msg);
        let msg = match self
            .on_setup_msg(msg)
            .or_else(|msg| self.on_github_msg(msg))
            .or_else(|msg| self.on_collect_msg(msg))
        {
            Ok(effects) => return effects,
            Err(msg) => msg,
        };
        match msg {
            Msg::Loaded { items, total } => {
                self.loading = false;
                // Stay on the same item when it is still listed.
                let current = self.selected_id();
                self.items = items;
                self.total = total.max(self.items.len());
                self.selected = current
                    .and_then(|id| self.items.iter().position(|r| r.item.id == id))
                    .unwrap_or_else(|| self.selected.min(self.items.len().saturating_sub(1)));
            }
            Msg::Debounced(generation) => {
                if generation == self.debounce.generation && self.debounce.pending {
                    return self.refetch();
                }
            }
            Msg::Overview(overview) => {
                if !self.settings.is_dirty() {
                    self.settings = SettingsState::from_config(&overview.config);
                }
                self.overview = *overview;
                return self.check_start();
            }
            Msg::SettingsSaved(saved) => self.on_settings_saved(*saved),
            Msg::SourcesSaved(saved, text) => {
                self.settings = SettingsState::from_config(&saved.config);
                self.overview.config = saved.config;
                let last = self.overview.config.sources.len().saturating_sub(1);
                self.sources.selected = self.sources.selected.min(last);
                self.info(text, Level::Success);
                return self.reload();
            }
            Msg::Detail(detail) => self.detail = Some(*detail),
            msg @ (Msg::Calendar(_)
            | Msg::GoogleStatus(_)
            | Msg::CalendarFailed(_)
            | Msg::Conflict(..)
            | Msg::Draft(..)
            | Msg::AutoSynced(_)
            | Msg::CalendarChanged(_)) => return self.on_calendar_msg(msg),
            Msg::Activity(days) => self.history.set_activity(days),
            Msg::Profile(profile) => self.profile = profile,
            Msg::DayEntries(date, entries) => self.history.entries = Some((date, entries)),
            Msg::EditorReady(id, edit) => {
                self.mode = Mode::Editor(Box::new(EditorState::new(id, *edit)));
            }
            Msg::Saved(id) => {
                self.info(format!("Saved #{id}"), Level::Success);
                self.detail_requested = None;
                return self.reload();
            }
            Msg::Image(url, thumb) => self.store_image(url, thumb),
            Msg::Acted(id, state) => {
                if self.detail_requested == Some(id) {
                    // Refresh history in Details.
                    self.detail_requested = None;
                }
                if let Some(r) = self.items.iter_mut().find(|r| r.item.id == id) {
                    r.item.state = state;
                }
                // Saved/liked counters in the header and sidebar.
                return vec![Effect::RefreshOverview];
            }
            Msg::Added(outcome) => return self.on_added(*outcome),
            Msg::Info(text) => self.info(text, Level::Info),
            // Handled by `on_setup_msg`, `on_github_msg` and `on_collect_msg`.
            Msg::CollectStarted(_)
            | Msg::SourceCollected(_)
            | Msg::Collected(_)
            | Msg::OnboardingSaved(..)
            | Msg::OnboardingRestarted(..)
            | Msg::GitHubChecked(..)
            | Msg::Located(_)
            | Msg::GitHub(_)
            | Msg::GitHubExcluded(_)
            | Msg::GitHubSyncing
            | Msg::GitHubSynced(_)
            | Msg::OpenSource(_)
            | Msg::OssSyncing(_)
            | Msg::OssSynced(..)
            | Msg::OssSaved(_)
            | Msg::PersonalizationChanged
            | Msg::OnboardingFailed(_) => {}
            Msg::Failed(text) => {
                self.loading = false;
                self.info(text, Level::Error);
            }
        }
        Vec::new()
    }
}

/// Logs how the enabled sources stood at their last collection: only what
/// the database recorded.
fn log_source_health(s: &mut startup::Startup, o: &Overview, now: std::time::Instant) {
    use startup::Level;
    let mut healthy = 0usize;
    let mut never = 0usize;
    let mut failing: Vec<(&str, i64)> = Vec::new();
    for source in o.config.sources.iter().filter(|s| s.enabled) {
        match o.states.iter().find(|st| st.source_name == source.name) {
            Some(st) if st.consecutive_failures > 0 => {
                failing.push((&source.name, st.consecutive_failures));
            }
            Some(st) if st.last_success_at.is_some() => healthy += 1,
            _ => never += 1,
        }
    }
    if healthy + never + failing.len() == 0 {
        s.log(now, Level::Info, "sources", "no sources enabled".into());
        return;
    }
    let mut parts = vec![format!("{healthy} healthy")];
    if !failing.is_empty() {
        parts.push(format!("{} failing", failing.len()));
    }
    if never > 0 {
        parts.push(format!("{never} not collected yet"));
    }
    let summary = parts.join(" · ");
    s.log(now, Level::Info, "sources", summary);
    for (name, failures) in failing.into_iter().take(3) {
        let times = if failures == 1 { "time" } else { "times" };
        s.log(
            now,
            Level::Failed,
            "sources",
            format!("{name} failed {failures} {times} in a row"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_sync_refreshes_quietly() {
        let mut state = State::default();
        assert_eq!(
            state.on_msg(Msg::AutoSynced(false)),
            vec![Effect::LoadGoogleStatus]
        );
        assert!(state.message.is_none(), "no message for a background sync");
        state.calendar.syncing = true;
        state.on_msg(Msg::CalendarFailed("offline".into()));
        assert!(!state.calendar.syncing, "a failed sync can be retried");
    }
    use chrono::Utc;
    use sentri_core::{CanonicalUrl, FeedItem, Opportunity, Relevance, SourceKind};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ranked(id: i64) -> Ranked {
        let url = CanonicalUrl::parse(&format!("https://x.example/{id}")).unwrap();
        Ranked {
            stars_week: None,
            item: FeedItem {
                id: OpportunityId(id),
                opportunity: Opportunity::new(
                    SourceKind::Rss,
                    "f",
                    url.as_str(),
                    &url,
                    &format!("Item {id}"),
                    Utc::now(),
                ),
                state: InteractionState::default(),
            },
            relevance: Relevance::default(),
        }
    }

    fn loaded(n: i64) -> State {
        let mut state = State::default();
        state.on_msg(Msg::loaded((1..=n).map(ranked).collect()));
        state
    }

    #[test]
    fn image_viewer_opens_only_with_a_ready_image_and_closes_in_place() {
        let mut s = loaded(3);
        s.keymap = keymap(&std::collections::BTreeMap::new());
        s.on_key(key(KeyCode::Down));
        s.on_key(key(KeyCode::Char('z')));
        assert_eq!(s.mode, Mode::Normal);
        assert!(s.message.as_ref().unwrap().0.contains("no image"));

        let url = "https://img.example/2.png".to_owned();
        s.items[1].item.opportunity.image_url = Some(url.clone());
        let effects = s.on_key(key(KeyCode::Char('z')));
        assert_eq!(
            effects,
            vec![Effect::LoadImage(url.clone())],
            "fetched on demand"
        );
        assert_eq!(s.mode, Mode::Normal);
        s.on_key(key(KeyCode::Char('z')));
        assert!(s.message.as_ref().unwrap().0.contains("still loading"));

        let thumb = sentri_app::Thumbnail::from_pixels(2, 2, &[[9, 9, 9]; 4]).unwrap();
        s.on_msg(Msg::Image(url.clone(), Some(thumb)));
        s.on_key(key(KeyCode::Char('z')));
        assert!(matches!(&s.mode, Mode::ImageViewer { url: u, .. } if *u == url));
        s.on_key(key(KeyCode::Char('j')));
        assert_eq!(s.selected, 1, "keys behind the viewer do nothing");
        s.on_key(key(KeyCode::Esc));
        assert_eq!(s.mode, Mode::Normal);
        assert_eq!(s.selected, 1, "context preserved");

        s.ui.images = ImageMode::Off;
        s.on_key(key(KeyCode::Char('z')));
        assert_eq!(s.mode, Mode::Normal);
        assert!(s.message.as_ref().unwrap().0.contains("Images are off"));
    }

    #[test]
    fn startup_says_when_graphics_are_turned_off() {
        let mut s = State::default();
        s.announce_graphics();
        assert_eq!(s.message, None, "nothing to say by default");
        s.graphics = crate::graphics::Graphics::text_with(crate::terminal::Diagnosis {
            emulator: crate::terminal::Emulator::Kitty,
            mode: ImageMode::Halfblock,
            ..crate::terminal::Diagnosis::default()
        });
        s.announce_graphics();
        let (text, _) = s.message.clone().unwrap();
        assert!(text.contains("kitty can show real images"), "{text}");
    }

    #[test]
    fn navigates_list_and_sections() {
        let mut s = loaded(3);
        s.on_key(key(KeyCode::Char('j')));
        s.on_key(key(KeyCode::Char('j')));
        s.on_key(key(KeyCode::Char('j')));
        assert_eq!(s.selected, 2);
        s.on_key(key(KeyCode::Char('g')));
        assert_eq!(s.selected, 0);
        assert_eq!(s.on_key(key(KeyCode::Tab)), vec![Effect::LoadFeed]);
        assert_eq!(s.current(), Section::Feed(FeedView::News));
        assert_eq!(s.on_key(key(KeyCode::Char('1'))), vec![Effect::LoadFeed]);
        assert_eq!(s.current(), Section::Dashboard);
        assert_eq!(
            s.on_key(key(KeyCode::BackTab)),
            vec![Effect::LoadFeed],
            "wraps to Settings"
        );
        assert_eq!(s.current(), Section::Settings);
    }

    #[test]
    fn interaction_keys_toggle_flags_of_selected_item() {
        let mut s = loaded(2);
        s.on_key(key(KeyCode::Down));
        let id = OpportunityId(2);
        assert_eq!(
            s.on_key(key(KeyCode::Char('l'))),
            vec![Effect::Act(id, Action::Set(Flag::Liked))]
        );
        s.on_msg(Msg::Acted(
            id,
            InteractionState {
                liked: true,
                ..InteractionState::default()
            },
        ));
        assert_eq!(
            s.on_key(key(KeyCode::Char('l'))),
            vec![Effect::Act(id, Action::Clear(Flag::Liked))]
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('s'))),
            vec![Effect::Act(id, Action::Set(Flag::Saved))]
        );
    }

    #[test]
    fn enter_opens_detail_and_records_view() {
        let mut s = loaded(1);
        assert_eq!(
            s.on_key(key(KeyCode::Enter)),
            vec![Effect::Act(OpportunityId(1), Action::Viewed)]
        );
        assert!(s.detail_open);
        s.on_key(key(KeyCode::Esc));
        assert!(!s.detail_open);
    }

    #[test]
    fn search_applies_text_and_escape_clears_it() {
        let mut s = loaded(1);
        s.on_key(key(KeyCode::Char('/')));
        for c in "rust".chars() {
            s.on_key(key(KeyCode::Char(c)));
        }
        assert_eq!(s.on_key(key(KeyCode::Enter)), vec![Effect::LoadFeed]);
        assert_eq!(s.query.text.as_deref(), Some("rust"));
        assert_eq!(s.effective_query().view, FeedView::All);
        // Esc outside the search bar clears the search.
        assert_eq!(s.on_key(key(KeyCode::Esc)), vec![Effect::LoadFeed]);
        assert_eq!(s.query.text, None);
    }

    #[test]
    fn search_reloads_while_typing_once_per_pause() {
        let mut s = loaded(1);
        s.on_key(key(KeyCode::Char('/')));
        assert_eq!(s.on_key(key(KeyCode::Char('r'))), vec![Effect::Debounce(1)]);
        assert_eq!(s.on_key(key(KeyCode::Char('u'))), vec![Effect::Debounce(2)]);
        assert_eq!(s.query.text.as_deref(), Some("ru"), "applied at once");
        // The first pause was overtaken by more typing.
        assert_eq!(s.on_msg(Msg::Debounced(1)), vec![]);
        assert_eq!(s.on_msg(Msg::Debounced(2)), vec![Effect::LoadFeed]);
        assert_eq!(s.on_msg(Msg::Debounced(2)), vec![], "only once");
        // Moving the cursor changes nothing.
        assert_eq!(s.on_key(key(KeyCode::Left)), vec![]);
        assert_eq!(s.on_key(key(KeyCode::Enter)), vec![], "already loaded");
        assert_eq!(s.mode, Mode::Normal);
    }

    #[test]
    fn escape_while_searching_restores_the_previous_search() {
        let mut s = loaded(1);
        s.query.text = Some("rust".into());
        s.on_key(key(KeyCode::Char('/')));
        s.on_key(key(KeyCode::Char('x')));
        assert_eq!(s.query.text.as_deref(), Some("rustx"));
        assert_eq!(s.on_key(key(KeyCode::Esc)), vec![Effect::LoadFeed]);
        assert_eq!(s.query.text.as_deref(), Some("rust"));
    }

    #[test]
    fn searching_from_the_dashboard_starts_at_discover() {
        let mut s = loaded(1);
        s.go_to(0);
        s.on_key(key(KeyCode::Char('/')));
        assert_eq!(s.current(), Section::Feed(FeedView::Discover));
        assert!(matches!(s.mode, Mode::Search { .. }));
    }

    #[test]
    fn reloads_keep_the_selected_item_and_count_everything() {
        let mut s = loaded(5);
        s.selected = 3; // Item 4
        s.on_msg(Msg::Loaded {
            items: [9, 4, 1].into_iter().map(ranked).collect(),
            total: 1200,
        });
        assert_eq!(s.selected, 1, "item 4 moved up");
        assert_eq!(s.total, 1200);
        s.on_msg(Msg::loaded(vec![ranked(7)]));
        assert_eq!(s.selected, 0, "gone: the closest position");
    }

    #[test]
    fn filter_panel_changes_reload_after_a_pause_and_clear_all() {
        let mut s = loaded(2);
        s.on_key(key(KeyCode::Char('f')));
        assert!(matches!(s.mode, Mode::Filters(_)));
        // Kind group, first kind (Jobs).
        s.on_key(key(KeyCode::Char('l')));
        s.on_key(key(KeyCode::Char('j')));
        assert_eq!(s.on_key(key(KeyCode::Char(' '))), vec![Effect::Debounce(1)]);
        assert_eq!(s.query.kinds, [sentri_core::Kind::Jobs]);
        assert_eq!(s.effective_query().view, FeedView::All, "news included");
        // Closing before the pause ends loads right away.
        assert_eq!(s.on_key(key(KeyCode::Esc)), vec![Effect::LoadFeed]);
        assert_eq!(s.on_msg(Msg::Debounced(1)), vec![]);
        assert_eq!(s.on_key(key(KeyCode::Char('X'))), vec![Effect::LoadFeed]);
        assert_eq!(s.query.kinds, []);
        assert_eq!(s.on_key(key(KeyCode::Char('X'))), vec![], "nothing left");
    }

    #[test]
    fn add_link_emits_effect() {
        let mut s = loaded(0);
        s.on_key(key(KeyCode::Char('n')));
        for c in "https://a.b".chars() {
            s.on_key(key(KeyCode::Char(c)));
        }
        assert_eq!(
            s.on_key(key(KeyCode::Enter)),
            vec![Effect::AddLink("https://a.b".into())]
        );
        assert_eq!(s.mode, Mode::Normal);
    }

    #[test]
    fn palette_filters_and_runs_commands() {
        let mut s = loaded(0);
        s.on_key(key(KeyCode::Char(':')));
        for c in "gosaved".chars() {
            s.on_key(key(KeyCode::Char(c)));
        }
        assert_eq!(
            s.palette_matches().first(),
            Some(&Command::GoTo(Section::Feed(FeedView::Saved)))
        );
        assert_eq!(s.on_key(key(KeyCode::Enter)), vec![Effect::LoadFeed]);
        assert_eq!(s.current(), Section::Feed(FeedView::Saved));
        assert_eq!(s.mode, Mode::Normal);
    }

    #[test]
    fn quick_filters_and_sort_reload() {
        let mut s = loaded(0);
        assert_eq!(s.on_key(key(KeyCode::Char('T'))), vec![Effect::LoadFeed]);
        assert!(s.query.with_travel);
        s.on_key(key(KeyCode::Char('S')));
        assert_eq!(s.query.sort, SortOrder::Newest);
        s.on_key(key(KeyCode::Char('F')));
        assert_eq!(s.query.price, Some(sentri_core::PriceFilter::Free));
    }

    #[test]
    fn peru_views_are_reachable_and_cfs_sorts_by_deadline() {
        let mut s = loaded(0);
        let communities = Section::ALL
            .iter()
            .position(|x| *x == Section::Feed(FeedView::Communities))
            .unwrap();
        s.go_to(communities);
        assert_eq!(s.current(), Section::Feed(FeedView::Communities));
        assert_eq!(
            s.current().label(),
            "Communities",
            "separate discovery view"
        );

        let cfs = Section::ALL
            .iter()
            .position(|x| *x == Section::Feed(FeedView::CallForSpeakers))
            .unwrap();
        s.go_to(cfs);
        assert_eq!(s.current(), Section::Feed(FeedView::CallForSpeakers));
        assert_eq!(s.query.sort, SortOrder::Deadline);
        assert_eq!(s.effective_query().view, FeedView::CallForSpeakers);
        // The automatic order stays in Call for Speakers.
        s.go_to(communities);
        assert_eq!(s.query.sort, SortOrder::Relevance);
    }

    #[test]
    fn country_and_region_filters_start_at_home_and_return_to_the_world() {
        let mut s = loaded(0);
        s.overview.config.profile.country_code = Some("PE".into());
        s.overview.config.discovery.countries = vec!["mx".into(), "PE".into()];
        s.overview.config.discovery.regions = vec![Region::Europe];

        assert_eq!(s.on_key(key(KeyCode::Char('N'))), vec![Effect::LoadFeed]);
        assert_eq!(s.query.countries, ["PE"]);
        s.on_key(key(KeyCode::Char('N')));
        assert_eq!(s.query.countries, ["MX"], "followed countries, no repeats");
        s.on_key(key(KeyCode::Char('N')));
        assert!(s.query.countries.is_empty(), "back to the whole world");

        s.on_key(key(KeyCode::Char('W')));
        assert_eq!(s.query.regions, [Region::LatinAmerica], "home region first");
        s.on_key(key(KeyCode::Char('W')));
        assert_eq!(s.query.regions, [Region::Europe], "then followed regions");
        for _ in 0..Region::ALL.len() - 1 {
            s.on_key(key(KeyCode::Char('W')));
        }
        assert!(s.query.regions.is_empty(), "every region, then the world");

        s.on_key(key(KeyCode::Char('N')));
        s.on_key(key(KeyCode::Char('W')));
        s.on_key(key(KeyCode::Char('P')));
        s.run_command(Command::Worldwide);
        assert!(s.query.countries.is_empty() && s.query.regions.is_empty());
        assert!(!s.query.open_to_country && s.query.location.is_none());

        s.run_command(Command::OnlyRemote);
        assert_eq!(s.query.modalities, [Modality::Online]);
        assert!(Command::all().contains(&Command::Worldwide));
    }

    #[test]
    fn modality_city_and_past_filters_cycle() {
        let mut s = loaded(0);
        assert_eq!(s.on_key(key(KeyCode::Char('M'))), vec![Effect::LoadFeed]);
        assert_eq!(s.query.modalities, vec![Modality::Online]);
        s.on_key(key(KeyCode::Char('M')));
        assert_eq!(s.query.modalities, vec![Modality::Hybrid]);
        s.on_key(key(KeyCode::Char('M')));
        assert_eq!(s.query.modalities, vec![Modality::InPerson]);
        s.on_key(key(KeyCode::Char('M')));
        assert_eq!(s.query.modalities.len(), 0);

        s.on_key(key(KeyCode::Char('L')));
        let first_city = s.query.location.clone();
        assert!(first_city.is_some());
        s.on_key(key(KeyCode::Char('L')));
        assert_ne!(s.query.location, first_city);

        s.on_key(key(KeyCode::Char('U')));
        assert!(s.query.only_upcoming);
        s.on_key(key(KeyCode::Char('H')));
        assert!(s.query.only_past);
        assert!(!s.query.only_upcoming, "past and upcoming are exclusive");
    }

    #[test]
    fn interactions_refresh_the_counters() {
        let mut s = loaded(1);
        let id = s.items[0].item.id;
        let effects = s.on_msg(Msg::Acted(id, InteractionState::default()));
        assert_eq!(effects, vec![Effect::RefreshOverview]);
    }

    #[test]
    fn calendar_section_query_is_by_deadline() {
        let mut s = loaded(0);
        s.section = Section::ALL
            .iter()
            .position(|x| *x == Section::Calendar)
            .unwrap();
        let q = s.effective_query();
        assert_eq!(q.sort, SortOrder::Deadline);
        assert!(q.only_upcoming);
    }

    #[test]
    fn fuzzy_matching() {
        assert!(fuzzy_match("gtsv", "Go to Saved"));
        assert!(fuzzy_match("", "anything"));
        assert!(!fuzzy_match("xyz", "Go to Saved"));
    }

    #[test]
    fn requests_detail_and_images_once_when_visible() {
        let mut s = loaded(2);
        assert_eq!(s.pending(), vec![], "details hidden");
        s.hit.detail_visible = true;
        s.items[0].item.opportunity.image_url = Some("https://img.example/a.png".into());
        assert_eq!(
            s.pending(),
            vec![
                Effect::LoadDetail(OpportunityId(1)),
                Effect::LoadImage("https://img.example/a.png".into())
            ]
        );
        assert_eq!(s.pending(), vec![], "not requested twice");
        s.on_key(key(KeyCode::Down));
        assert_eq!(s.pending(), vec![Effect::LoadDetail(OpportunityId(2))]);
        s.ui.images = ImageMode::Off;
        s.on_key(key(KeyCode::Up));
        s.images.clear();
        assert_eq!(s.pending(), vec![Effect::LoadDetail(OpportunityId(1))]);
    }

    #[test]
    fn decoded_images_in_memory_are_bounded() {
        let mut s = loaded(1);
        let thumb = Thumbnail::from_pixels(1, 1, &[[0; 3]]);
        for i in 0..IMAGES_IN_MEMORY + 5 {
            s.on_msg(Msg::Image(
                format!("https://img.example/{i}.png"),
                thumb.clone(),
            ));
        }
        s.on_msg(Msg::Image("https://img.example/broken.png".into(), None));
        let ready = s
            .images
            .values()
            .filter(|slot| matches!(slot, ImageSlot::Ready(_)))
            .count();
        assert_eq!(ready, IMAGES_IN_MEMORY);
        assert!(
            s.image(Some("https://img.example/0.png")).is_none(),
            "oldest dropped"
        );
        assert!(s.image(Some("https://img.example/20.png")).is_some());
        assert_eq!(
            s.images.get("https://img.example/broken.png"),
            Some(&ImageSlot::Failed),
            "failures are remembered so they are not retried every frame"
        );
    }

    #[test]
    fn opening_history_loads_activity_and_the_day() {
        let mut s = loaded(0);
        let index = Section::ALL
            .iter()
            .position(|x| *x == Section::Feed(FeedView::History))
            .unwrap();
        let effects = s.go_to(index);
        assert!(effects.contains(&Effect::LoadActivity));
        assert!(effects.iter().any(|e| matches!(e, Effect::LoadDay(_))));
    }

    #[test]
    fn remapped_shortcuts_replace_defaults() {
        let mut s = loaded(1);
        s.keymap = keymap(&[("like".to_owned(), "f".to_owned())].into_iter().collect());
        assert_eq!(
            s.on_key(key(KeyCode::Char('f'))),
            vec![Effect::Act(OpportunityId(1), Action::Set(Flag::Liked))]
        );
        assert_eq!(s.on_key(key(KeyCode::Char('l'))), vec![], "old key is free");
        s.on_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert!(matches!(s.mode, Mode::Palette { .. }), "ctrl-p alias");
    }

    #[test]
    fn collect_key_emits_effect() {
        let mut s = loaded(0);
        assert_eq!(s.on_key(key(KeyCode::Char('R'))), vec![Effect::Collect]);
        assert!(s.collecting.is_some());
        assert!(
            s.on_key(key(KeyCode::Char('R'))).is_empty(),
            "one at a time"
        );
    }

    #[test]
    fn quits() {
        let mut s = loaded(0);
        s.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(s.quit);
    }

    fn github_index() -> usize {
        Section::ALL
            .iter()
            .position(|s| *s == Section::GitHub)
            .unwrap()
    }

    #[test]
    fn github_section_reads_locally_and_auto_syncs_once() {
        let mut s = State::default();
        let effects = s.go_to(github_index());
        assert_eq!(
            effects,
            [
                Effect::LoadGitHub,
                Effect::LoadOpenSource,
                Effect::AutoSyncGitHub
            ]
        );
        assert!(!s.loading, "no feed load for this section");
        s.go_to(1);
        assert_eq!(
            s.go_to(github_index()),
            [Effect::LoadGitHub, Effect::LoadOpenSource],
            "the automatic check runs once per session"
        );
    }

    #[test]
    fn open_source_syncs_per_scope_and_writes_choices_locally() {
        use sentri_app::OssScope;
        let mut s = State::default();
        s.go_to(github_index());
        s.overview.config.github.username = Some("me".into());
        assert_eq!(
            s.on_key(key(KeyCode::Char('T'))),
            vec![Effect::AutoSyncOpenSource],
            "Contributions tab, first visit"
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('r'))),
            vec![Effect::SyncOpenSource(OssScope::Contributions)]
        );
        assert_eq!(s.on_key(key(KeyCode::Char('r'))), vec![], "already running");
        let after = s.on_msg(Msg::OssSynced(
            OssScope::Contributions,
            Err("rate limited (HTTP 403) until 12:00 UTC".into()),
        ));
        assert_eq!(after, vec![Effect::LoadOpenSource]);
        assert!(!s.github.oss.syncing_issues);
        assert!(s.message.as_ref().unwrap().0.contains("until 12:00"));
        // The Open Source tab syncs its own scope.
        s.on_key(key(KeyCode::Char('T')));
        assert_eq!(
            s.on_key(key(KeyCode::Char('r'))),
            vec![Effect::SyncOpenSource(OssScope::Projects)]
        );
        s.on_key(key(KeyCode::Char('T')));
        assert_eq!(
            s.on_key(key(KeyCode::Char('r'))),
            vec![Effect::SyncOpenSource(OssScope::Explore)]
        );
        assert!(s.github.explore.syncing);
        s.on_msg(Msg::OssSynced(OssScope::Explore, Ok("9 trending".into())));
        assert!(!s.github.explore.syncing);
        assert_eq!(
            s.on_msg(Msg::OssSaved(Ok("Following".into()))),
            vec![Effect::LoadOpenSource]
        );
    }

    #[test]
    fn github_sync_runs_one_at_a_time_and_reloads_after() {
        let mut s = State::default();
        s.go_to(github_index());
        assert_eq!(s.on_key(key(KeyCode::Char('r'))), vec![], "no username");
        s.overview.config.github.username = Some("me".into());
        assert_eq!(s.on_key(key(KeyCode::Char('r'))), vec![Effect::SyncGitHub]);
        assert_eq!(s.on_key(key(KeyCode::Char('r'))), vec![], "already running");
        let after = s.on_msg(Msg::GitHubSynced(Err("rate limited (HTTP 403)".into())));
        assert_eq!(after, vec![Effect::LoadGitHub]);
        assert!(!s.github.syncing);
        assert!(s.message.as_ref().unwrap().0.contains("rate limited"));
    }

    #[test]
    fn github_keeps_global_keys_and_hands_searches_to_discover() {
        let mut s = State::default();
        s.go_to(github_index());
        // Section switching still works.
        assert!(s.on_key(key(KeyCode::Tab)).contains(&Effect::LoadFeed));
        s.go_to(github_index());
        let effects = s.github_request(github::Request::Search(sentri_core::github::SearchLink {
            text: "tech:\"Rust\"".into(),
            kinds: vec![sentri_core::Kind::Courses],
        }));
        assert_eq!(s.current(), Section::Feed(FeedView::Discover));
        assert_eq!(s.query.text.as_deref(), Some("tech:\"Rust\""));
        assert_eq!(s.query.kinds, [sentri_core::Kind::Courses]);
        assert_eq!(effects, vec![Effect::LoadFeed], "loaded once");
    }

    #[test]
    fn restored_filters_keep_this_sessions_search_and_remember_the_chosen_sort() {
        let mut s = State::default();
        s.query.text = Some("rust".into());
        s.query.limit = Some(500);
        s.restore_filters(FeedQuery {
            technologies: vec!["Go".into()],
            sort: SortOrder::Newest,
            text: Some("old search".into()),
            ..FeedQuery::default()
        });
        assert_eq!(s.query.technologies, ["Go"]);
        assert_eq!(s.query.sort, SortOrder::Newest);
        assert_eq!(s.query.text.as_deref(), Some("rust"));
        assert_eq!(s.query.limit, Some(500));
        assert!(
            s.message
                .as_ref()
                .is_some_and(|(m, _)| m.contains("last session"))
        );

        // Call for Speakers sorts by deadline on its own; that is not kept.
        let cfs = Section::ALL
            .iter()
            .position(|x| *x == Section::Feed(FeedView::CallForSpeakers))
            .unwrap();
        s.query.sort = SortOrder::Relevance;
        s.go_to(cfs);
        assert_eq!(s.query.sort, SortOrder::Deadline);
        assert_eq!(s.filters_to_remember().sort, SortOrder::Relevance);
        // Open Source starts with the week's most starred, also on its own.
        let open_source = Section::ALL
            .iter()
            .position(|x| *x == Section::Feed(FeedView::OpenSource))
            .unwrap();
        s.go_to(open_source);
        assert_eq!(s.query.sort, SortOrder::Trending);
        assert_eq!(s.filters_to_remember().sort, SortOrder::Relevance);
        s.go_to(1);
        assert_eq!(s.query.sort, SortOrder::Relevance);
        s.query.sort = SortOrder::Newest;
        s.go_to(open_source);
        assert_eq!(s.query.sort, SortOrder::Newest, "your choice wins");

        let mut quiet = State::default();
        quiet.restore_filters(FeedQuery::default());
        assert_eq!(quiet.message, None, "nothing to announce");
    }
}
