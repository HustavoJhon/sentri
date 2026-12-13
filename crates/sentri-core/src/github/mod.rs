//! GitHub Intelligence for your own repositories ("My Projects").
//!
//! Pure rules over data the sync stored: technology detection
//! ([`tech`]), activity states and growth ([`activity`]), the technology
//! profile ([`stack`]), recommendations ([`insights`]) and list filtering
//! ([`filter`]). Nothing here talks to GitHub.

pub mod activity;
pub mod filter;
pub mod insights;
pub mod repo;
pub mod stack;
pub mod tech;

pub use activity::{Activity, Growth};
pub use filter::{RepoFilter, RepoSort};
pub use insights::{Recommendation, Rule, SearchLink};
pub use repo::{Analysis, Project, Release, Repo, Snapshot};
pub use stack::{LanguageShare, StackProfile, TechUse};
pub use tech::{Confidence, Detection, Evidence, TechKind};
