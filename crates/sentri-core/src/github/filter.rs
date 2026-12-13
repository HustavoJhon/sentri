//! Searching, filtering and sorting your repositories, in memory (hundreds
//! of rows), with the same search syntax as the feed plus `is:` states.
//!
//! - `tui`, `"terminal ui"`: name, description, topics, languages or
//!   technologies (words match as prefixes);
//! - `tech:docker` / `lang:rust`: technologies and languages;
//! - `tag:cli` (or `topic:cli`): topics; `title:` the name; `desc:` the
//!   description;
//! - `is:active`, `is:occasional`, `is:inactive`, `is:archived`,
//!   `is:fork`, `is:private`, `is:new`, `is:pending` (not analyzed yet).

use chrono::{DateTime, Utc};

use super::activity::{self, Activity};
use super::repo::Project;
use crate::search::{Search, SearchField, Term};

/// List order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepoSort {
    /// Commits in the last 12 weeks, then the last push.
    #[default]
    Activity,
    Pushed,
    Stars,
    Updated,
    Created,
    Name,
}

impl RepoSort {
    pub const ALL: [Self; 6] = [
        Self::Activity,
        Self::Pushed,
        Self::Stars,
        Self::Updated,
        Self::Created,
        Self::Name,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::Pushed => "last push",
            Self::Stars => "stars",
            Self::Updated => "updated",
            Self::Created => "created",
            Self::Name => "name",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Activity => Self::Pushed,
            Self::Pushed => Self::Stars,
            Self::Stars => Self::Updated,
            Self::Updated => Self::Created,
            Self::Created => Self::Name,
            Self::Name => Self::Activity,
        }
    }
}

/// A state selected with `is:`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Is {
    State(Activity),
    Fork,
    Private,
    New,
    Pending,
}

impl Is {
    fn parse(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "fork" | "forks" => Self::Fork,
            "private" | "privado" => Self::Private,
            "new" | "nuevo" => Self::New,
            "pending" | "pendiente" => Self::Pending,
            other => Self::State(Activity::parse(other)?),
        })
    }
}

/// Parsed repository search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RepoFilter {
    pub search: Search,
    /// Every one must hold.
    pub is: Vec<Is>,
}

impl RepoFilter {
    pub fn parse(input: &str) -> Self {
        let mut is = Vec::new();
        let mut rest = Vec::new();
        for word in input.split_whitespace() {
            match word
                .split_once(':')
                .filter(|(k, _)| k.eq_ignore_ascii_case("is"))
                .and_then(|(_, v)| Is::parse(v))
            {
                Some(state) => is.push(state),
                None => rest.push(word),
            }
        }
        Self {
            search: Search::parse(&rest.join(" ")),
            is,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.search.is_empty() && self.is.is_empty()
    }

    pub fn matches(&self, p: &Project, now: DateTime<Utc>) -> bool {
        self.is.iter().all(|is| match is {
            Is::State(state) => Activity::of(&p.repo, now) == *state,
            Is::Fork => p.repo.fork,
            Is::Private => p.repo.private,
            Is::New => activity::is_new(&p.repo, now),
            Is::Pending => !p.analysis_current(),
        }) && self.search.terms.iter().all(|t| term_matches(t, p))
    }
}

/// Lowercase words, keeping `+` and `#` (C++, C#) like the feed index.
pub(crate) fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#'))
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

fn texts(p: &Project, field: Option<SearchField>) -> Vec<String> {
    let r = &p.repo;
    let techs = || {
        let mut out: Vec<String> = p
            .technologies()
            .iter()
            .flat_map(|d| [d.name.clone(), d.id.clone()])
            .collect();
        out.extend(r.language.clone());
        out.extend(
            p.analysis
                .iter()
                .flat_map(|a| a.languages.iter().map(|(l, _)| l.clone())),
        );
        out
    };
    match field {
        Some(SearchField::Title) => vec![r.name.clone()],
        Some(SearchField::Description) => r.description.clone().into_iter().collect(),
        Some(SearchField::Tag) => r.topics.clone(),
        Some(SearchField::Tech) => techs(),
        _ => {
            let mut all = vec![r.full_name.clone()];
            all.extend(r.description.clone());
            all.extend(r.topics.iter().cloned());
            all.extend(techs());
            all
        }
    }
}

fn term_matches(term: &Term, p: &Project) -> bool {
    term_matches_in(term, &texts(p, term.field))
}

/// Whether one search term matches any of `texts` (words as prefixes,
/// quoted phrases exactly). Shared by every GitHub list.
pub(crate) fn term_matches_in(term: &Term, texts: &[String]) -> bool {
    let wanted = words(&term.text);
    if wanted.is_empty() {
        return true;
    }
    texts.iter().any(|text| {
        let have = words(text);
        if term.exact {
            have.windows(wanted.len()).any(|w| w == wanted.as_slice())
        } else {
            wanted
                .iter()
                .all(|w| have.iter().any(|h| h.starts_with(w.as_str())))
        }
    })
}

/// Sorts in place; ties are broken by name so the order is stable.
pub fn sort(projects: &mut [&Project], order: RepoSort) {
    let name = |p: &Project| p.repo.full_name.to_lowercase();
    match order {
        RepoSort::Activity => projects.sort_by_cached_key(|p| {
            let commits = p.analysis.as_ref().and_then(|a| a.commits_in(12));
            (
                std::cmp::Reverse(commits.unwrap_or(0)),
                std::cmp::Reverse(p.repo.last_push()),
                name(p),
            )
        }),
        RepoSort::Pushed => {
            projects.sort_by_cached_key(|p| (std::cmp::Reverse(p.repo.last_push()), name(p)));
        }
        RepoSort::Stars => {
            projects.sort_by_cached_key(|p| (std::cmp::Reverse(p.repo.stars), name(p)));
        }
        RepoSort::Updated => {
            projects.sort_by_cached_key(|p| (std::cmp::Reverse(p.repo.updated_at), name(p)));
        }
        RepoSort::Created => {
            projects.sort_by_cached_key(|p| (std::cmp::Reverse(p.repo.created_at), name(p)));
        }
        RepoSort::Name => projects.sort_by_cached_key(|p| name(p)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::repo::{Analysis, Repo};
    use crate::github::tech::{Confidence, Detection, Evidence, TechKind};
    use chrono::Duration;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn project(name: &str, pushed: i64, stars: u64) -> Project {
        Project {
            repo: Repo {
                full_name: format!("me/{name}"),
                name: name.into(),
                description: Some(format!("The {name} terminal UI")),
                language: Some("Rust".into()),
                topics: vec!["cli".into()],
                pushed_at: Some(now() - Duration::days(pushed)),
                created_at: Some(now() - Duration::days(pushed + 10)),
                stars,
                ..Repo::default()
            },
            analysis: Some(Analysis {
                pushed_at: Some(now() - Duration::days(pushed)),
                technologies: vec![Detection {
                    id: "docker".into(),
                    name: "Docker".into(),
                    kind: TechKind::Infrastructure,
                    confidence: Confidence::Detected,
                    evidence: vec![Evidence::File {
                        path: "Dockerfile".into(),
                    }],
                }],
                ..Analysis::default()
            }),
            ..Project::default()
        }
    }

    fn hits(filter: &str, projects: &[Project]) -> Vec<String> {
        let f = RepoFilter::parse(filter);
        projects
            .iter()
            .filter(|p| f.matches(p, now()))
            .map(|p| p.repo.name.clone())
            .collect()
    }

    #[test]
    fn text_fields_and_states() {
        let mut old = project("sentri-legacy", 400, 1);
        old.analysis = None;
        let mut fork = project("ratatui", 5, 0);
        fork.repo.fork = true;
        let projects = vec![project("sentri", 2, 9), old, fork];
        assert_eq!(hits("sent", &projects), ["sentri", "sentri-legacy"]);
        assert_eq!(hits("tech:dock", &projects), ["sentri", "ratatui"]);
        assert_eq!(
            hits("lang:rust is:active", &projects),
            ["sentri", "ratatui"]
        );
        assert_eq!(hits("is:inactive", &projects), ["sentri-legacy"]);
        assert_eq!(hits("is:pending", &projects), ["sentri-legacy"]);
        assert_eq!(hits("is:fork", &projects), ["ratatui"]);
        assert_eq!(hits("is:new", &projects), ["sentri", "ratatui"]);
        assert_eq!(hits("tag:cli \"terminal ui\"", &projects).len(), 3);
        assert_eq!(hits("\"ui terminal\"", &projects), Vec::<String>::new());
        assert_eq!(hits("title:terminal", &projects), Vec::<String>::new());
        // An unknown state stays plain text (and matches nothing here).
        assert_eq!(hits("is:finished", &projects), Vec::<String>::new());
        assert!(RepoFilter::parse("  ").is_empty());
    }

    #[test]
    fn sorts_are_stable_and_documented() {
        let mut busy = project("b-busy", 20, 1);
        let mut weekly = vec![0; 52];
        weekly[51] = 7;
        busy.analysis.as_mut().unwrap().weekly_commits = Some(weekly);
        let projects = [busy, project("a-recent", 1, 5), project("c-star", 50, 99)];
        let names = |order| {
            let mut refs: Vec<&Project> = projects.iter().collect();
            sort(&mut refs, order);
            refs.iter().map(|p| p.repo.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(names(RepoSort::Activity), ["b-busy", "a-recent", "c-star"]);
        assert_eq!(names(RepoSort::Pushed), ["a-recent", "b-busy", "c-star"]);
        assert_eq!(names(RepoSort::Stars), ["c-star", "a-recent", "b-busy"]);
        assert_eq!(names(RepoSort::Name), ["a-recent", "b-busy", "c-star"]);
        let mut order = RepoSort::default();
        for _ in 0..RepoSort::ALL.len() {
            order = order.next();
        }
        assert_eq!(order, RepoSort::Activity);
    }
}
