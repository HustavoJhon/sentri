//! GitHub Intelligence for your own repositories ("My Projects").
//!
//! Pure rules over data the sync stored. Nothing here talks to GitHub.

pub mod repo;
pub mod tech;

pub use repo::{Analysis, Project, Release, Repo, Snapshot};
pub use tech::{Confidence, Detection, Evidence, TechKind};
