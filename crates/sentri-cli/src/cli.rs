//! Command line definition.

use std::path::PathBuf;

use chrono::{DateTime, NaiveDate, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use sentri_core::{
    Category, DateFilter, FeedView, Flag, ItemStatus, Kind, Language, Modality, Region, SortOrder,
    SourceKind,
};

#[derive(Debug, Parser)]
#[command(
    name = "sentri",
    version,
    about = "SENTRI — personal opportunity radar",
    long_about = "SENTRI — personal opportunity radar.\n\nRun without a command to open the TUI."
)]
pub struct Cli {
    /// Configuration file (default: `~/.config/sentri/config.toml` or `$SENTRI_CONFIG`).
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Add a link found while browsing.
    Add(AddArgs),
    /// Correct or complete an opportunity's data.
    Edit {
        id: i64,
        #[command(flatten)]
        fields: FieldArgs,
        /// Set any field: `--set author_handle=@ana` (see `sentri fields`).
        #[arg(long = "set", value_name = "FIELD=VALUE")]
        set: Vec<String>,
        /// Restore a field to its detected value (repeatable).
        #[arg(long = "reset", value_name = "FIELD")]
        reset: Vec<String>,
        /// Personal notes (empty string clears them).
        #[arg(long)]
        notes: Option<String>,
        /// Personal priority: low, medium or high.
        #[arg(long)]
        priority: Option<String>,
    },
    /// List editable fields.
    Fields,
    /// Calendar: upcoming entries (without a subcommand), Google Calendar
    /// authorization, sync, and entries. Nothing is written to Google
    /// without your confirmation.
    Calendar {
        /// Days shown when no subcommand is given.
        #[arg(long, default_value_t = 30)]
        days: i64,
        #[command(subcommand)]
        command: Option<CalendarCommand>,
    },
    /// Add an opportunity's dates to SENTRI's calendar (does not enroll you).
    Schedule { id: i64 },
    /// Read changes from Google Calendar (same as `calendar sync`).
    Sync,
    /// Check the Google Calendar setup (never sends anything to Google).
    CalendarDoctor,
    /// Explain how this terminal draws images: emulator, tmux, detected
    /// graphics protocol, active renderer and why.
    Terminal,
    /// Check this installation: binary, PATH, configuration, data, and how
    /// to update or uninstall SENTRI the way it was installed.
    Doctor,
    /// Update SENTRI the way it was installed: from a checkout it pulls new
    /// commits and rebuilds; otherwise it runs the installer or `cargo
    /// install` again. Configuration, database and cache are kept.
    Update {
        /// Only print the commands that would run.
        #[arg(long)]
        check: bool,
        /// Rebuild the checkout as it is, without `git pull`.
        #[arg(long)]
        no_pull: bool,
        /// What `[updates] auto = true` runs when the interface opens: update
        /// if there is something new, clean up, print nothing.
        #[arg(long, hide = true, conflicts_with_all = ["check", "no_pull"])]
        background: bool,
    },
    /// Free disk space: build files over `updates.max_build_gb`, old cached
    /// images, old copies of the configuration and a large log. Your data
    /// is never touched.
    Clean {
        /// Only show what would be removed.
        #[arg(long)]
        check: bool,
        /// Remove all build files, whatever their size.
        #[arg(long)]
        all: bool,
    },
    /// Open the setup wizard again the next time the interface starts.
    /// Saved answers are kept and prefilled.
    Onboarding,
    /// Suggest where you are, from your GitHub profile, the network and the
    /// system time zone. Changes nothing without `--save` or `--city`.
    /// Asks get.geojs.io, which sees your IP address like any site.
    Locate {
        /// Save the suggestion as your location.
        #[arg(long)]
        save: bool,
        /// Save this city instead of the suggested one.
        #[arg(long, value_name = "CITY")]
        city: Option<String>,
    },
    /// Show or set your level as a developer, used to rank jobs.
    Level {
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(sentri_core::Level::NAMES))]
        level: Option<String>,
    },
    /// Show or set the language to read: only Spanish, only English, or any.
    /// Items whose language is unclear and what you saved always stay.
    Language {
        #[arg(value_parser = clap::builder::PossibleValuesParser::new(sentri_core::Language::NAMES))]
        language: Option<String>,
    },
    /// Re-apply the current news stance rules to stored news (dry run by
    /// default). Manual edits, likes, saves and notes are never changed.
    ReclassifyNews {
        /// Write the changes (a batch id is printed for undo).
        #[arg(long, conflicts_with = "undo")]
        apply: bool,
        /// Undo a previous batch.
        #[arg(long, value_name = "BATCH")]
        undo: Option<String>,
    },
    /// Search opportunities by keywords.
    Search {
        #[arg(required = true)]
        words: Vec<String>,
        #[command(flatten)]
        filters: FeedArgs,
    },
    /// Show the ranked feed.
    Feed {
        #[arg(long, value_enum, default_value_t = ViewArg::Discover)]
        view: ViewArg,
        #[command(flatten)]
        filters: FeedArgs,
    },
    /// Saved opportunities.
    Saved(FeedArgs),
    /// Liked opportunities.
    Liked(FeedArgs),
    /// Jobs and internships.
    Jobs(FeedArgs),
    /// Courses and training.
    Courses(FeedArgs),
    /// Events, conferences, workshops and meetups.
    Events(FeedArgs),
    /// Recent tech news.
    News(FeedArgs),
    /// Details of one opportunity and why it is recommended.
    Show { id: i64 },
    /// Toggle like.
    Like { id: i64 },
    /// Toggle saved.
    Save { id: i64 },
    /// Toggle dismissed.
    Dismiss { id: i64 },
    /// Set a status flag (applied, enrolled, completed, interesting…).
    Mark {
        id: i64,
        #[arg(value_enum)]
        flag: FlagArg,
    },
    /// Clear a status flag.
    Unmark {
        id: i64,
        #[arg(value_enum)]
        flag: FlagArg,
    },
    /// Recent actions.
    History {
        #[arg(long, default_value_t = 30)]
        limit: u32,
    },
    /// Database statistics and source status.
    Status,
    /// Fetch new opportunities from enabled sources now.
    Collect {
        /// Only this source (also works for disabled sources).
        #[arg(long)]
        source: Option<String>,
    },
    /// List configured sources and their last run.
    Sources,
    /// Collect continuously in the background (use with systemd).
    Daemon {
        /// Minutes between cycles (default: `daemon.interval_minutes`).
        #[arg(long, value_parser = clap::value_parser!(u64).range(15..))]
        interval: Option<u64>,
    },
    /// Manage the configuration file.
    #[command(subcommand)]
    Config(ConfigCommand),
    /// Your GitHub repositories: sync, list, technology profile and
    /// recommendations (read-only; see `docs/github.md`).
    #[command(subcommand)]
    Github(GithubCommand),
    /// Write a consistent copy of the database (never overwrites).
    Backup { target: PathBuf },
}

#[derive(Debug, Subcommand)]
pub enum GithubCommand {
    /// Sync with GitHub (read-only). By default your repositories: list
    /// them and analyze what changed.
    Sync {
        /// Only the repository list and counters (no analysis).
        #[arg(long)]
        list_only: bool,
        /// What to sync.
        #[arg(long, value_enum, default_value_t = SyncScopeArg::Mine)]
        scope: SyncScopeArg,
    },
    /// The GitHub token: system keyring or `token_env` (never printed).
    #[command(subcommand)]
    Auth(AuthCommand),
    /// Projects to discover: for you, trending this week or month (by stars
    /// gained) and similar to your repositories (no network; `sync --scope
    /// explore` reads them). Search syntax as in `open-source`.
    Explore {
        #[arg(long, value_enum, default_value_t = ExploreListArg::ForYou)]
        list: ExploreListArg,
        /// How many to show.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        query: Vec<String>,
    },
    /// Starred and followed projects (no network). Search syntax:
    /// `is:following`, `is:active`, `is:quiet`, `lang:rust`, `owner:x`…
    #[command(alias = "oss")]
    OpenSource {
        #[arg(long, value_enum, default_value_t = OssSortArg::Activity)]
        sort: OssSortArg,
        query: Vec<String>,
    },
    /// Issues open for contributors, scored against your profile (no
    /// network). Search syntax: `is:saved`, `is:gfi`, `label:docs`,
    /// `repo:owner/name`, `lang:go`, `updated:7d`…
    Issues {
        #[arg(long, value_enum, default_value_t = IssueSortArg::Score)]
        sort: IssueSortArg,
        query: Vec<String>,
    },
    /// Suggestions about projects, with their evidence (no network).
    Suggest,
    /// Follow a project in SENTRI (your GitHub stars are not touched).
    Follow { repo: String },
    /// Stop following or ignoring a project.
    Unfollow { repo: String },
    /// Hide a project from lists and suggestions.
    Ignore { repo: String },
    /// Set a project note; no text clears it.
    Note { repo: String, text: Vec<String> },
    /// Save an issue (`owner/name#7` or its id).
    Save { issue: String },
    /// Dismiss an issue: it leaves the list and suggestions.
    Dismiss { issue: String },
    /// Clear an issue's saved or dismissed mark.
    Unmark { issue: String },
    /// Set an issue note; no text clears it.
    IssueNote { issue: String, text: Vec<String> },
    /// Stored repositories (no network). Search with the TUI syntax:
    /// `tech:docker`, `lang:rust`, `is:active`, `is:archived`, words…
    Repos {
        #[arg(long, value_enum, default_value_t = RepoSortArg::Activity)]
        sort: RepoSortArg,
        query: Vec<String>,
    },
    /// Technology profile from the analyzed repositories, with the tiers the
    /// feed matches (no network).
    Stack,
    /// Leave one of your repositories (`owner/name`) or a wrongly detected
    /// technology out of the analysis and recommendations.
    Exclude {
        #[arg(value_enum)]
        kind: ExcludeKindArg,
        name: String,
    },
    /// Count an excluded repository or technology again.
    Include {
        #[arg(value_enum)]
        kind: ExcludeKindArg,
        name: String,
    },
    /// What is excluded from the analysis.
    Exclusions,
    /// Rule-based recommendations with their evidence (no network).
    Insights,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ExploreListArg {
    /// What fits your repositories, technologies and interests.
    ForYou,
    /// Most stars gained this week (GitHub Trending).
    Week,
    /// Most stars gained this month (GitHub Trending).
    Month,
    /// Most in common with one of your repositories.
    Similar,
}

impl From<ExploreListArg> for sentri_core::github::explore::List {
    fn from(l: ExploreListArg) -> Self {
        match l {
            ExploreListArg::ForYou => Self::ForYou,
            ExploreListArg::Week => Self::Week,
            ExploreListArg::Month => Self::Month,
            ExploreListArg::Similar => Self::Similar,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ExcludeKindArg {
    Repo,
    Tech,
}

impl From<ExcludeKindArg> for sentri_app::ExclusionKind {
    fn from(k: ExcludeKindArg) -> Self {
        match k {
            ExcludeKindArg::Repo => Self::Repo,
            ExcludeKindArg::Tech => Self::Tech,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum CalendarCommand {
    /// Google Calendar authorization.
    #[command(subcommand)]
    Auth(CalendarAuthCommand),
    /// Upcoming entries with their ids, origin and sync state.
    List {
        #[arg(long, default_value_t = 30)]
        days: i64,
    },
    /// Read changes from Google Calendar. It never writes to Google.
    Sync,
    /// Create an entry. It stays in SENTRI unless `--google` (asks first).
    Create {
        /// Title.
        #[arg(required = true)]
        title: Vec<String>,
        #[command(flatten)]
        event: EventArgs,
        /// Also create it in Google Calendar (after confirmation).
        #[arg(long)]
        google: bool,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Review and add an opportunity's event. Only dates published by the
    /// source are used; without one, `--date` is required.
    Add {
        /// Opportunity id.
        id: i64,
        /// Title (default: the opportunity's).
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        event: EventArgs,
        /// Also create it in Google Calendar (after confirmation).
        #[arg(long)]
        google: bool,
        /// Do not ask for confirmation.
        #[arg(long)]
        yes: bool,
    },
    /// Send an entry to Google Calendar: create it, or send the changes made
    /// here. Asks for confirmation.
    Publish {
        id: i64,
        #[arg(long)]
        yes: bool,
    },
    /// Delete an entry here. With `--google`, delete it in Google Calendar
    /// too (asks for confirmation).
    Delete {
        id: i64,
        #[arg(long)]
        google: bool,
        #[arg(long)]
        yes: bool,
    },
    /// Open an event in Google Calendar in the browser.
    Open { id: i64 },
    /// Entries changed here, in conflict, or deleted in Google.
    Pending,
    /// Settle a conflict. Lists both versions without options; nothing is
    /// sent to Google (publish afterwards).
    Resolve {
        id: i64,
        /// Fields to take from Google (title, description, location, start,
        /// end, all-day, time-zone); the rest keep your version.
        #[arg(long, value_delimiter = ',')]
        take_google: Vec<String>,
        /// Take every field from Google.
        #[arg(long, conflicts_with = "take_google")]
        all_google: bool,
        /// Keep every field of your version.
        #[arg(long, conflicts_with_all = ["take_google", "all_google"])]
        keep_mine: bool,
    },
    /// Keep an entry only in SENTRI, dropping its link to Google (nothing
    /// changes in Google).
    Unlink { id: i64 },
}

/// When and where an event happens.
#[derive(Debug, Clone, Default, clap::Args)]
pub struct EventArgs {
    /// Date, `YYYY-MM-DD`.
    #[arg(long)]
    pub date: Option<String>,
    /// Start time `HH:MM`; without it the event is all-day.
    #[arg(long)]
    pub start: Option<String>,
    /// End time `HH:MM`.
    #[arg(long)]
    pub end: Option<String>,
    /// Last day, for events over several days or past midnight.
    #[arg(long)]
    pub end_date: Option<String>,
    /// IANA time zone of the times (default: your local zone).
    #[arg(long)]
    pub zone: Option<String>,
    #[arg(long)]
    pub location: Option<String>,
    #[arg(long)]
    pub description: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum CalendarAuthCommand {
    /// Whether SENTRI is authorized, where the OAuth client comes from, and
    /// the sync state. Offline.
    Status,
    /// Authorize SENTRI in your browser (scope: calendar events only).
    Connect,
    /// Revoke SENTRI's access in Google and forget it here (asks first).
    Disconnect {
        /// Only forget it here; do not contact Google.
        #[arg(long)]
        local_only: bool,
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Debug, Subcommand)]
pub enum AuthCommand {
    /// Where the token comes from (offline unless `--check`).
    Status {
        /// Ask GitHub whose token it is and the quotas (costs no quota).
        #[arg(long)]
        check: bool,
    },
    /// Store a token in the system keyring. It is read from the terminal
    /// without echo, or as one line from standard input; never as an
    /// argument.
    Set {
        /// Store without asking GitHub whether the token works.
        #[arg(long)]
        no_verify: bool,
    },
    /// Remove the stored token from the system keyring.
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum SyncScopeArg {
    /// Your repositories (My Projects).
    Mine,
    /// Trending projects and projects similar to yours.
    Explore,
    /// Stars and the activity of starred and followed projects.
    OpenSource,
    /// Issue search, saved issues and their repositories.
    Contributions,
    /// Everything, in that order.
    All,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum OssSortArg {
    Activity,
    Release,
    Starred,
    Stars,
    Name,
}

impl From<OssSortArg> for sentri_core::github::OssSort {
    fn from(arg: OssSortArg) -> Self {
        match arg {
            OssSortArg::Activity => Self::Activity,
            OssSortArg::Release => Self::Release,
            OssSortArg::Starred => Self::Starred,
            OssSortArg::Stars => Self::Stars,
            OssSortArg::Name => Self::Name,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum IssueSortArg {
    Score,
    Updated,
    Created,
    Repo,
}

impl From<IssueSortArg> for sentri_core::github::ContribSort {
    fn from(arg: IssueSortArg) -> Self {
        match arg {
            IssueSortArg::Score => Self::Score,
            IssueSortArg::Updated => Self::Updated,
            IssueSortArg::Created => Self::Created,
            IssueSortArg::Repo => Self::Repo,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum RepoSortArg {
    Activity,
    Pushed,
    Stars,
    Updated,
    Created,
    Name,
}

impl From<RepoSortArg> for sentri_core::github::RepoSort {
    fn from(arg: RepoSortArg) -> Self {
        match arg {
            RepoSortArg::Activity => Self::Activity,
            RepoSortArg::Pushed => Self::Pushed,
            RepoSortArg::Stars => Self::Stars,
            RepoSortArg::Updated => Self::Updated,
            RepoSortArg::Created => Self::Created,
            RepoSortArg::Name => Self::Name,
        }
    }
}

#[derive(Debug, Subcommand)]
pub enum ConfigCommand {
    /// Write the commented default configuration.
    Init,
    /// Print the configuration path in use.
    Path,
    /// Validate the configuration.
    Check,
}

#[derive(Debug, Args)]
pub struct AddArgs {
    pub url: String,
    #[command(flatten)]
    pub fields: FieldArgs,
}

/// Fields the user can set when adding or editing.
#[derive(Debug, Args, Default)]
pub struct FieldArgs {
    /// Title, if the page does not provide a good one.
    #[arg(long)]
    pub title: Option<String>,
    #[arg(long)]
    pub summary: Option<String>,
    #[arg(long, value_parser = parse_category)]
    pub category: Option<Category>,
    #[arg(long, value_parser = parse_modality)]
    pub modality: Option<Modality>,
    #[arg(long)]
    pub location: Option<String>,
    /// Event or course start (YYYY-MM-DD or RFC 3339).
    #[arg(long, value_parser = parse_date)]
    pub starts: Option<DateTime<Utc>>,
    /// Application deadline (YYYY-MM-DD or RFC 3339).
    #[arg(long, value_parser = parse_date)]
    pub deadline: Option<DateTime<Utc>>,
    /// Extra tag (repeatable).
    #[arg(long = "tag")]
    pub tags: Vec<String>,
}

/// Feed filters; each flag is an independent toggle.
#[derive(Debug, Args, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct FeedArgs {
    #[arg(long, default_value_t = 25)]
    pub limit: u32,
    #[arg(long, value_enum, default_value_t = SortArg::Relevance)]
    pub sort: SortArg,
    /// Search text, same syntax as the TUI: words (prefixes), "phrases",
    /// `title:`, `org:`, `place:`, `tech:`, `source:`…
    #[arg(long)]
    pub search: Option<String>,
    /// A technology the item names as a whole word (repeatable; any of
    /// them): `--technology rust --technology go`.
    #[arg(long, visible_alias = "tech")]
    pub technology: Vec<String>,
    /// A connector kind (rss, github, remotive…) or a configured source
    /// name such as gdg-lima (repeatable; any of them).
    #[arg(long, value_parser = parse_source)]
    pub source: Vec<SourceArg>,
    #[arg(long, value_parser = parse_category)]
    pub category: Vec<Category>,
    /// remote (online), hybrid, onsite (in person) or global (open to
    /// candidates from anywhere); repeatable.
    #[arg(long, value_parser = parse_modality)]
    pub modality: Vec<ModalityArg>,
    /// Only this language, instead of the one in your profile: spanish (es),
    /// english (en) or any.
    #[arg(long, alias = "lang", value_parser = parse_language)]
    pub language: Option<Language>,
    #[arg(long)]
    pub location: Option<String>,
    /// In, or open to, this country (ISO code such as PE, MX; repeatable).
    #[arg(long, value_parser = parse_country)]
    pub country: Vec<String>,
    /// In, or open to, this region: `latam`, `north_america`, `europe`, `asia`,
    /// `africa`, `oceania` (repeatable).
    #[arg(long, value_parser = parse_region)]
    pub region: Vec<Region>,
    /// In or near this city (repeatable; adds up with `--country` and
    /// `--region`).
    #[arg(long)]
    pub city: Vec<String>,
    /// Kind of item: jobs, internships, scholarships, hackathons, events,
    /// courses, competitions, open-source, news, communities (repeatable).
    #[arg(long, value_parser = parse_kind)]
    pub kind: Vec<Kind>,
    /// What you did with it: new, read, saved, favorite, dismissed, applied,
    /// scheduled (repeatable; any of them), or upcoming (still ahead).
    #[arg(long, value_parser = parse_status)]
    pub status: Vec<StatusArg>,
    /// When it happens: today, week (next 7 days), month (next 30 days),
    /// upcoming, a day (YYYY-MM-DD) or a range (YYYY-MM-DD..YYYY-MM-DD).
    #[arg(long, value_parser = parse_date_filter)]
    pub date: Option<DateFilter>,
    /// From this local day (YYYY-MM-DD, included). A source name is still
    /// accepted here for compatibility; prefer `--source`.
    #[arg(long, value_parser = parse_from)]
    pub from: Option<FromArg>,
    /// Until this local day (YYYY-MM-DD, included).
    #[arg(long, value_parser = parse_day)]
    pub to: Option<NaiveDate>,
    /// Only remote opportunities (same as `--modality remote`).
    #[arg(long)]
    pub remote: bool,
    /// Only opportunities open to candidates from anywhere (same as
    /// `--modality global`).
    #[arg(long, visible_alias = "worldwide")]
    pub global: bool,
    /// Only free opportunities.
    #[arg(long, conflicts_with = "paid")]
    pub free: bool,
    /// Only paid opportunities.
    #[arg(long)]
    pub paid: bool,
    #[arg(long)]
    pub certificate: bool,
    #[arg(long)]
    pub prizes: bool,
    /// Only opportunities covering travel or accommodation.
    #[arg(long)]
    pub travel: bool,
    /// Only opportunities open to your country (stated by the source or read
    /// from its published candidate locations).
    #[arg(long)]
    pub eligible: bool,
    /// Hide opportunities whose deadline passed.
    #[arg(long)]
    pub upcoming: bool,
    #[arg(long)]
    pub min_score: Option<i32>,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
pub enum SortArg {
    #[default]
    Relevance,
    Newest,
    Deadline,
    /// Next upcoming date (event or deadline) first.
    Soonest,
    /// Best match with your interests first.
    Interests,
    /// Best match with the technologies of your GitHub projects first.
    Technology,
    /// Closest to home first.
    Location,
    /// Grouped by category, newest first in each.
    Category,
    /// Grouped by source name, newest first in each.
    Source,
    /// Most stars gained on GitHub this week first.
    Trending,
}

/// `--source`: a connector kind or a configured source name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceArg {
    Kind(SourceKind),
    Name(String),
}

/// `--modality`: a stored modality, or open to anyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalityArg {
    Modality(Modality),
    Global,
}

/// `--status`: what you did with it, or still ahead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusArg {
    Item(ItemStatus),
    Upcoming,
}

/// `--from`: a day, or (older usage) a source name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FromArg {
    Day(NaiveDate),
    Source(String),
}

impl From<SortArg> for SortOrder {
    fn from(s: SortArg) -> Self {
        match s {
            SortArg::Relevance => Self::Relevance,
            SortArg::Newest => Self::Newest,
            SortArg::Deadline => Self::Deadline,
            SortArg::Soonest => Self::Soonest,
            SortArg::Interests => Self::Interests,
            SortArg::Technology => Self::Technology,
            SortArg::Location => Self::Location,
            SortArg::Category => Self::Category,
            SortArg::Source => Self::Source,
            SortArg::Trending => Self::Trending,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum ViewArg {
    Discover,
    /// Matches your projects (GitHub) or interests, with the reasons.
    Recommended,
    News,
    All,
    Jobs,
    Courses,
    Events,
    Hackathons,
    Scholarships,
    Volunteering,
    OpenSource,
    Communities,
    CallForSpeakers,
    Travel,
    Liked,
    Saved,
    Interesting,
    Applied,
    Enrolled,
    Completed,
    Dismissed,
    History,
}

impl From<ViewArg> for FeedView {
    fn from(v: ViewArg) -> Self {
        match v {
            ViewArg::Discover => Self::Discover,
            ViewArg::Recommended => Self::Recommended,
            ViewArg::News => Self::News,
            ViewArg::All => Self::All,
            ViewArg::Jobs => Self::Jobs,
            ViewArg::Courses => Self::Courses,
            ViewArg::Events => Self::Events,
            ViewArg::Hackathons => Self::Hackathons,
            ViewArg::Scholarships => Self::Scholarships,
            ViewArg::Volunteering => Self::Volunteering,
            ViewArg::OpenSource => Self::OpenSource,
            ViewArg::Communities => Self::Communities,
            ViewArg::CallForSpeakers => Self::CallForSpeakers,
            ViewArg::Travel => Self::Travel,
            ViewArg::Liked => Self::Liked,
            ViewArg::Saved => Self::Saved,
            ViewArg::Interesting => Self::Interesting,
            ViewArg::Applied => Self::Applied,
            ViewArg::Enrolled => Self::Enrolled,
            ViewArg::Completed => Self::Completed,
            ViewArg::Dismissed => Self::Dismissed,
            ViewArg::History => Self::History,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum FlagArg {
    Liked,
    Saved,
    Dismissed,
    Interesting,
    Applied,
    Enrolled,
    Completed,
}

impl From<FlagArg> for Flag {
    fn from(f: FlagArg) -> Self {
        match f {
            FlagArg::Liked => Self::Liked,
            FlagArg::Saved => Self::Saved,
            FlagArg::Dismissed => Self::Dismissed,
            FlagArg::Interesting => Self::Interesting,
            FlagArg::Applied => Self::Applied,
            FlagArg::Enrolled => Self::Enrolled,
            FlagArg::Completed => Self::Completed,
        }
    }
}

fn parse_category(s: &str) -> Result<Category, String> {
    s.parse().map_err(|_| {
        let names: Vec<&str> = Category::ALL.iter().map(|c| c.as_str()).collect();
        format!("expected one of: {}", names.join(", "))
    })
}

fn parse_modality(s: &str) -> Result<ModalityArg, String> {
    if matches!(
        s.trim().to_lowercase().as_str(),
        "global" | "worldwide" | "anywhere"
    ) {
        return Ok(ModalityArg::Global);
    }
    match s.parse() {
        Ok(Modality::Unknown) | Err(_) => {
            Err("expected one of: remote, hybrid, onsite, global".into())
        }
        Ok(m) => Ok(ModalityArg::Modality(m)),
    }
}

fn parse_language(s: &str) -> Result<Language, String> {
    match s.trim().to_lowercase().as_str() {
        "any" | "all" => Ok(Language::Any),
        "spanish" | "es" | "español" => Ok(Language::Spanish),
        "english" | "en" => Ok(Language::English),
        _ => Err(format!("expected one of: {}", Language::NAMES.join(", "))),
    }
}

fn parse_day(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d")
        .map_err(|_| format!("{s:?}: expected a day as YYYY-MM-DD"))
}

/// A day, or a source name (what `--from` meant before `--source` took
/// names). Anything that looks like a date must be a valid one.
fn parse_from(s: &str) -> Result<FromArg, String> {
    let looks_like_date = s.trim().chars().next().is_some_and(|c| c.is_ascii_digit());
    if looks_like_date {
        return parse_day(s).map(FromArg::Day);
    }
    if valid_source_name(s) {
        Ok(FromArg::Source(s.to_owned()))
    } else {
        Err(format!("{s:?}: expected a day as YYYY-MM-DD"))
    }
}

fn valid_source_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

fn parse_country(s: &str) -> Result<String, String> {
    sentri_core::country::normalize_code(s)
        .map(str::to_owned)
        .ok_or_else(|| format!("{s:?} is not an ISO 3166-1 alpha-2 code (PE, MX, US…)"))
}

fn parse_region(s: &str) -> Result<Region, String> {
    s.parse().map_err(|_| {
        let names: Vec<&str> = Region::ALL.iter().map(|r| r.as_str()).collect();
        format!("expected one of: {}", names.join(", "))
    })
}

/// Lowercase name with `-` for spaces ("open-source").
fn slug(label: &str) -> String {
    label.to_lowercase().replace([' ', '_'], "-")
}

fn parse_kind(s: &str) -> Result<Kind, String> {
    Kind::ALL
        .into_iter()
        .find(|k| slug(k.label()) == slug(s))
        .ok_or_else(|| {
            let names: Vec<String> = Kind::ALL.iter().map(|k| slug(k.label())).collect();
            format!("expected one of: {}", names.join(", "))
        })
}

fn parse_status(s: &str) -> Result<StatusArg, String> {
    if matches!(slug(s).as_str(), "upcoming" | "future") {
        return Ok(StatusArg::Upcoming);
    }
    ItemStatus::ALL
        .into_iter()
        .find(|k| slug(k.label()) == slug(s))
        .map(StatusArg::Item)
        .ok_or_else(|| {
            let names: Vec<String> = ItemStatus::ALL.iter().map(|k| slug(k.label())).collect();
            format!("expected one of: {}, upcoming", names.join(", "))
        })
}

pub fn parse_date_filter(s: &str) -> Result<DateFilter, String> {
    Ok(match s.to_lowercase().as_str() {
        "today" => DateFilter::Today,
        "week" | "7d" => DateFilter::Next7Days,
        "month" | "30d" => DateFilter::Next30Days,
        "upcoming" => DateFilter::Upcoming,
        _ => {
            let (from, to) = s.split_once("..").unwrap_or((s, s));
            let day = |d: &str| {
                NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").map_err(|_| {
                    format!(
                        "{d:?}: expected today, week, month, upcoming or YYYY-MM-DD[..YYYY-MM-DD]"
                    )
                })
            };
            DateFilter::Custom {
                from: day(from)?,
                to: day(to)?,
            }
        }
    })
}

fn parse_source(s: &str) -> Result<SourceArg, String> {
    if let Ok(kind) = s.parse() {
        return Ok(SourceArg::Kind(kind));
    }
    if valid_source_name(s) {
        Ok(SourceArg::Name(s.to_owned()))
    } else {
        Err(format!(
            "{s:?}: expected a connector kind (rss, github…) or a source name from `sentri sources`"
        ))
    }
}

/// Accepts `YYYY-MM-DD` (midnight UTC) or a full RFC 3339 timestamp.
pub fn parse_date(s: &str) -> Result<DateTime<Utc>, String> {
    if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(date.and_hms_opt(0, 0, 0).unwrap_or_default().and_utc());
    }
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.to_utc())
        .map_err(|_| format!("invalid date {s:?}; use YYYY-MM-DD"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_github_commands() {
        let cli = Cli::try_parse_from([
            "sentri",
            "github",
            "repos",
            "--sort",
            "stars",
            "is:active",
            "tech:rust",
        ])
        .unwrap();
        let Some(Command::Github(GithubCommand::Repos { sort, query })) = cli.command else {
            panic!("expected github repos");
        };
        assert!(matches!(sort, RepoSortArg::Stars));
        assert_eq!(query, ["is:active", "tech:rust"]);
        assert!(Cli::try_parse_from(["sentri", "github", "sync", "--list-only"]).is_ok());
        let cli =
            Cli::try_parse_from(["sentri", "github", "sync", "--scope", "contributions"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Github(GithubCommand::Sync {
                scope: SyncScopeArg::Contributions,
                ..
            }))
        ));
        assert!(Cli::try_parse_from(["sentri", "github", "auth", "set"]).is_ok());
        assert!(
            Cli::try_parse_from(["sentri", "github", "auth", "set", "ghp_secret"]).is_err(),
            "the token is never an argument"
        );
        assert!(Cli::try_parse_from(["sentri", "github", "oss", "is:following"]).is_ok());
        assert!(Cli::try_parse_from(["sentri", "github", "save", "tokio-rs/axum#7"]).is_ok());
        assert!(
            Cli::try_parse_from(["sentri", "github", "star", "tokio-rs/axum"]).is_err(),
            "stars are never changed"
        );
        assert!(
            Cli::try_parse_from(["sentri", "github", "push"]).is_err(),
            "read-only commands only"
        );
    }

    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_panel_filters() {
        let cli = Cli::parse_from([
            "sentri",
            "search",
            "rust",
            "--kind",
            "open-source",
            "--kind",
            "News",
            "--status",
            "saved",
            "--date",
            "2026-12-01..2026-12-31",
            "--from",
            "gdg-lima",
            "--city",
            "Cusco",
            "--sort",
            "soonest",
        ]);
        let Command::Search { filters, .. } = cli.command.unwrap() else {
            panic!("expected search");
        };
        assert_eq!(filters.kind, [Kind::OpenSource, Kind::News]);
        assert_eq!(filters.status, [StatusArg::Item(ItemStatus::Saved)]);
        assert!(matches!(filters.date, Some(DateFilter::Custom { .. })));
        assert_eq!(filters.from, Some(FromArg::Source("gdg-lima".into())));
        assert_eq!(filters.city, ["Cusco"]);
        assert_eq!(SortOrder::from(filters.sort), SortOrder::Soonest);
        assert_eq!(parse_date_filter("week"), Ok(DateFilter::Next7Days));
        assert!(parse_date_filter("someday").is_err());
        assert!(parse_kind("pets").unwrap_err().contains("open-source"));
    }

    #[test]
    fn parses_calendar_commands() {
        let cli = Cli::try_parse_from(["sentri", "calendar"]).unwrap();
        assert!(matches!(
            cli.command,
            Some(Command::Calendar {
                days: 30,
                command: None
            })
        ));
        for args in [
            &["sentri", "calendar", "auth", "status"][..],
            &["sentri", "calendar", "auth", "connect"],
            &["sentri", "calendar", "auth", "disconnect", "--local-only"],
            &["sentri", "calendar", "sync"],
            &["sentri", "calendar", "list", "--days", "7"],
            &["sentri", "calendar", "open", "4"],
            &["sentri", "calendar", "publish", "4", "--yes"],
            &["sentri", "calendar", "delete", "4", "--google"],
            &[
                "sentri",
                "calendar",
                "add",
                "12",
                "--date",
                "2026-12-20",
                "--start",
                "18:00",
            ],
            &[
                "sentri",
                "calendar",
                "resolve",
                "4",
                "--take-google",
                "title,start",
            ],
        ] {
            assert!(Cli::try_parse_from(args).is_ok(), "{args:?}");
        }
        let cli = Cli::try_parse_from([
            "sentri",
            "calendar",
            "create",
            "Rust",
            "meetup",
            "--date",
            "2026-12-20",
            "--start",
            "18:00",
            "--zone",
            "America/Lima",
            "--google",
        ])
        .unwrap();
        let Some(Command::Calendar {
            command:
                Some(CalendarCommand::Create {
                    title,
                    event,
                    google,
                    yes,
                }),
            ..
        }) = cli.command
        else {
            panic!("expected calendar create");
        };
        assert_eq!(title, ["Rust", "meetup"]);
        assert_eq!(event.zone.as_deref(), Some("America/Lima"));
        assert!(google && !yes, "Google needs a confirmation unless --yes");
        assert!(
            Cli::try_parse_from([
                "sentri",
                "calendar",
                "resolve",
                "4",
                "--all-google",
                "--keep-mine"
            ])
            .is_err()
        );
    }

    #[test]
    fn parses_add_with_overrides() {
        let cli = Cli::parse_from([
            "sentri",
            "add",
            "https://example.com",
            "--category",
            "hackathon",
            "--deadline",
            "2026-12-01",
            "--tag",
            "ai",
        ]);
        let Some(Command::Add(args)) = cli.command else {
            panic!("expected add");
        };
        assert_eq!(args.fields.category, Some(Category::Hackathon));
        assert_eq!(args.fields.tags, ["ai"]);
        assert_eq!(
            args.fields.deadline.unwrap().to_rfc3339(),
            "2026-12-01T00:00:00+00:00"
        );
    }

    #[test]
    fn rejects_bad_dates() {
        assert!(parse_date("01/12/2026").is_err());
    }
}
