//! GitHub Intelligence: your repositories ("My Projects"), the projects
//! you star or follow ("Open Source") and issues open for contributors
//! ("Contributions").
//!
//! Pure rules over data the sync stored: technology detection
//! ([`tech`]), activity states and growth ([`activity`], [`oss`]), the
//! technology profile ([`stack`]) and what the feed matches from it
//! ([`matching`]), recommendations ([`insights`],
//! [`oss::suggest`]), projects to discover ([`explore`]), issue matching ([`contrib`]) and list filtering
//! ([`filter`], [`qualifiers`]). Nothing here talks to GitHub.

pub mod activity;
pub mod contrib;
pub mod explore;
pub mod filter;
pub mod insights;
pub mod matching;
pub mod oss;
pub mod qualifiers;
pub mod repo;
pub mod stack;
pub mod tech;

pub use activity::{Activity, Growth};
pub use contrib::{
    ContribFilter, ContribSort, Contribution, Issue, IssueMark, LabelKind, Mark, Match,
    MatchProfile, Relation,
};
pub use explore::{Found, Period, Pick, Trend};
pub use filter::{RepoFilter, RepoSort};
pub use insights::{Recommendation, Rule, SearchLink};
pub use matching::{Exclusions, ProfileTech, TechProfile, Tier};
pub use oss::{OssFilter, OssRepo, OssSort, Pulse, RepoActivity, Track, Tracking};
pub use repo::{Analysis, Project, Release, Repo, Snapshot};
pub use stack::{LanguageShare, StackProfile, TechUse};
pub use tech::{Confidence, Detection, Evidence, TechKind};
