//! SENTRI application layer: configuration and use cases.
//!
//! Interfaces (TUI, CLI, daemon, future API) call into this crate instead of
//! talking to storage or connectors directly.

pub mod browser;
pub mod calendar;
pub mod collect;
pub mod config;
pub mod daemon;
pub mod filters;
pub mod gcal;
pub mod github;
pub mod google;
pub mod image_source;
pub mod images;
pub mod keys;
pub mod links;
pub mod locate;
pub mod opensource;
pub mod paths;
pub mod profile;
pub mod ranking;
pub mod secrets;
pub mod service;
pub mod settings;
pub mod timezone;

pub use calendar::{CalendarData, EventForm};
pub use collect::{CollectReport, draft_config};
pub use config::{
    CardsConfig, ColorMode, Config, ConfigError, DaemonConfig, DashboardConfig, GitHubConfig,
    HttpConfig, ImageMode, OnboardingConfig, SourceConfig, UiConfig, UpdatesConfig,
};
pub use daemon::DaemonError;
pub use gcal::{Connection, GoogleStatus, GoogleSyncReport, Published, SyncTrigger};
pub use github::{ProjectsView, SyncMode, SyncReport, TokenCheck, TokenStatus};
pub use images::{ImageError, Thumbnail};
pub use links::{AddLinkError, AddOutcome, LinkOverrides};
pub use locate::{Basis, Clues, Place};
pub use opensource::{OpenSourceView, OssScope, OssSyncReport, Scored};
pub use profile::{GitHubProfile, GitHubSignals, Lookup};
pub use ranking::{Ranked, rank};
pub use sentri_storage::{Applied, CalendarSync, EntryConflict, ExclusionKind};
pub use sentri_storage::{
    CollectionRun, Daily, DayActivity, DayEntry, EditState, HistoryEntry, Insights, NewEntry,
    Override, ResourceSync, RunStatus, Sighting, SourceState, StanceChange, Stats,
};
pub use service::{AppError, FeedPage, Sentri};
