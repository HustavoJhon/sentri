//! A repository as GitHub reports it, and what SENTRI learned analyzing it.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::tech::Detection;

/// Repository metadata from the listing endpoints (one request per 100
/// repositories). Every field is GitHub's, none is computed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Repo {
    /// GitHub's numeric id: stable across renames.
    pub id: i64,
    /// `owner/name`.
    pub full_name: String,
    pub name: String,
    pub description: Option<String>,
    pub html_url: String,
    /// Primary language as GitHub reports it.
    pub language: Option<String>,
    pub topics: Vec<String>,
    pub fork: bool,
    pub archived: bool,
    pub private: bool,
    pub default_branch: String,
    /// SPDX id; `None` when GitHub found no license.
    pub license: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub pushed_at: Option<DateTime<Utc>>,
    pub stars: u64,
    pub forks: u64,
    /// Open issues **and** pull requests (GitHub counts both).
    pub open_issues: u64,
}

impl Repo {
    /// When the code last changed: the last push, or the creation date for
    /// a repository nobody pushed to.
    pub fn last_push(&self) -> Option<DateTime<Utc>> {
        self.pushed_at.or(self.created_at)
    }
}

/// A published release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub tag: String,
    pub name: Option<String>,
    pub published_at: Option<DateTime<Utc>>,
    pub prerelease: bool,
    /// The release page on GitHub (absent in analyses stored before it).
    #[serde(default)]
    pub url: Option<String>,
    /// The start of the release notes, as plain text.
    #[serde(default)]
    pub summary: Option<String>,
}

/// What a deep analysis found (a few requests per repository, repeated only
/// after a new push or when it is a week old).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Analysis {
    pub analyzed_at: Option<DateTime<Utc>>,
    /// The repository's `pushed_at` when it was analyzed.
    pub pushed_at: Option<DateTime<Utc>>,
    /// Bytes of code per language, largest first (GitHub's languages API).
    pub languages: Vec<(String, u64)>,
    pub technologies: Vec<Detection>,
    /// Latest releases, newest first (at most a handful).
    pub releases: Vec<Release>,
    /// Open pull requests; `None` when unknown. Capped at one page (100).
    pub open_pulls: Option<u64>,
    /// Commits per week by all authors over the last 52 weeks, oldest
    /// first. `None` while GitHub computes them or when unavailable.
    pub weekly_commits: Option<Vec<u32>>,
    /// The file list was too large and only part of it was analyzed.
    pub tree_truncated: bool,
}

impl Analysis {
    /// Commits in the last `weeks` weeks, when known.
    pub fn commits_in(&self, weeks: usize) -> Option<u32> {
        let weekly = self.weekly_commits.as_ref()?;
        Some(weekly.iter().rev().take(weeks).sum())
    }
}

/// Stars, forks and open issues on one day: growth is measured between
/// snapshots, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub day: NaiveDate,
    pub stars: u64,
    pub forks: u64,
    pub open_issues: u64,
}

/// A repository with everything stored about it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Project {
    pub repo: Repo,
    pub analysis: Option<Analysis>,
    /// Oldest first.
    pub snapshots: Vec<Snapshot>,
    /// No longer in the listing (deleted, renamed away or made private):
    /// kept, never deleted, and shown as such.
    pub missing_since: Option<DateTime<Utc>>,
}

impl Project {
    pub fn technologies(&self) -> &[Detection] {
        self.analysis
            .as_ref()
            .map_or(&[][..], |a| a.technologies.as_slice())
    }

    /// The analysis' technologies plus those the description names (as
    /// inferred), without repeating one already found in the code.
    pub fn detections(&self) -> Vec<Detection> {
        let mut out = self.technologies().to_vec();
        if let Some(description) = &self.repo.description {
            for d in super::tech::from_description(description) {
                if !out.iter().any(|known| known.id == d.id) {
                    out.push(d);
                }
            }
        }
        out
    }

    /// Whether the stored analysis describes the current code.
    pub fn analysis_current(&self) -> bool {
        self.analysis
            .as_ref()
            .is_some_and(|a| a.pushed_at == self.repo.pushed_at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commits_are_summed_from_the_most_recent_weeks() {
        let mut weekly = vec![0; 52];
        weekly[51] = 3;
        weekly[50] = 2;
        weekly[0] = 9;
        let a = Analysis {
            weekly_commits: Some(weekly),
            ..Analysis::default()
        };
        assert_eq!(a.commits_in(4), Some(5));
        assert_eq!(a.commits_in(52), Some(14));
        assert_eq!(Analysis::default().commits_in(4), None);
    }

    #[test]
    fn last_push_falls_back_to_creation() {
        let created = DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z")
            .unwrap()
            .to_utc();
        let repo = Repo {
            created_at: Some(created),
            ..Repo::default()
        };
        assert_eq!(repo.last_push(), Some(created));
    }
}
