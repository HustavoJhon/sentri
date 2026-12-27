//! SENTRI domain: opportunity models and business rules.
//!
//! This crate is pure: it performs no I/O and has no async runtime, so it can be
//! reused from the TUI, the CLI, the daemon and a future HTTP API.

pub mod calendar;
pub mod calendar_sync;
pub mod category;
pub mod classify;
pub mod country;
pub mod dates;
pub mod discovery;
pub mod edit;
pub mod error;
pub mod geo;
pub mod github;
pub mod interaction;
pub mod language;
pub mod level;
pub mod link;
pub mod modality;
pub mod opportunity;
pub mod profile;
pub mod query;
pub mod salary;
pub mod scoring;
pub mod search;
pub mod source;
pub mod text;
pub mod zone;

pub use calendar::{CalendarEntry, EntryKind, SyncPolicy};
pub use category::Category;
pub use discovery::{Discovery, Topic};
pub use edit::{Annotations, EditError, Field, FieldKind};
pub use error::ParseError;
pub use geo::{Reach, Region};
pub use interaction::{Action, Flag, InteractionState};
pub use language::Language;
pub use level::Level;
pub use link::{CanonicalUrl, LinkError};
pub use modality::Modality;
pub use opportunity::{
    Author, ContentKind, Cost, Dates, Eligibility, FeedItem, Opportunity, OpportunityId, Perks,
    Stance,
};
pub use profile::{Interest, Priority, Profile};
pub use query::{
    DateFilter, DateRange, FeedQuery, FeedView, ItemStatus, Kind, PriceFilter, SortOrder,
};
pub use salary::{Salary, SalaryPeriod};
pub use scoring::{Affinity, Interacted, Reason, Relevance, Scorer, Weights};
pub use search::{Search, SearchField};
pub use source::SourceKind;
