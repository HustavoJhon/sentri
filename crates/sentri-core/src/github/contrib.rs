//! Contributions: open issues that maintainers labeled for outside help,
//! found with GitHub's issue search and ranked against your technology
//! profile with a fixed, explainable point table.
//!
//! A match means the project uses technologies that also appear in your
//! repositories. It is not a measure of your experience, of the issue's
//! difficulty, or of the chance that a contribution is accepted; SENTRI
//! shows none of those.

use std::collections::BTreeSet;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::activity;
use super::filter::term_matches_in;
use super::oss::{Pulse, ago};
use super::qualifiers;
use super::repo::{Project, Repo};
use super::stack::StackProfile;
use super::tech::{self, TechKind};
use crate::search::{Search, SearchField};

/// Base of every issue search: open issues (not pull requests), nobody
/// assigned, in repositories that are not archived.
pub const BASE_QUERY: &str = "is:issue is:open no:assignee archived:false";
/// Languages searched (your largest by code).
pub const QUERY_LANGUAGES: usize = 3;
/// Repositories per `repo:` batch, and batches per sync.
pub const REPO_BATCH: usize = 6;
pub const REPO_BATCHES: usize = 2;
/// Searches per sync: GitHub allows 10 per minute without a token, and
/// two are left for anything else.
pub const MAX_QUERIES: usize = 8;
/// Results read per search (one page, freshest first).
pub const RESULTS_PER_QUERY: usize = 50;
/// GitHub rejects longer queries.
pub const MAX_QUERY_CHARS: usize = 256;

/// Labels maintainers use to invite contributions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelKind {
    GoodFirstIssue,
    HelpWanted,
}

impl LabelKind {
    pub const ALL: [Self; 2] = [Self::GoodFirstIssue, Self::HelpWanted];

    pub const fn label(self) -> &'static str {
        match self {
            Self::GoodFirstIssue => "good first issue",
            Self::HelpWanted => "help wanted",
        }
    }

    /// Recognizes the label and its common spellings.
    pub fn of(label: &str) -> Option<Self> {
        let l = normalize_label(label);
        if l.contains("good first issue") || l.contains("first timers only") {
            Some(Self::GoodFirstIssue)
        } else if l.contains("help wanted") {
            Some(Self::HelpWanted)
        } else {
            None
        }
    }
}

fn normalize_label(label: &str) -> String {
    label
        .to_lowercase()
        .replace(['-', '_', ':'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Labels that mean the issue is not real work.
pub fn excluded_label(label: &str) -> bool {
    matches!(
        normalize_label(label).as_str(),
        "duplicate" | "invalid" | "wontfix" | "won't fix" | "wont fix" | "spam" | "not planned"
    )
}

/// An issue from GitHub's search, sanitized.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Issue {
    pub id: i64,
    pub number: u64,
    /// `owner/name`.
    pub repo: String,
    pub title: String,
    /// The start of the description, as plain text.
    pub excerpt: Option<String>,
    pub url: String,
    pub labels: Vec<String>,
    pub comments: u64,
    pub assignees: u32,
    pub open: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl Issue {
    pub fn owner(&self) -> &str {
        self.repo.split('/').next().unwrap_or("")
    }
}

/// Your choice about an issue, kept only in SENTRI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Saved,
    Dismissed,
}

impl Mark {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::Dismissed => "dismissed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "saved" => Some(Self::Saved),
            "dismissed" => Some(Self::Dismissed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IssueMark {
    pub mark: Option<Mark>,
    pub note: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// An issue with what SENTRI knows around it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Contribution {
    pub issue: Issue,
    /// The language GitHub matched with `language:` (the repository's
    /// primary language), when the issue came from a language search.
    pub language: Option<String>,
    pub first_seen_at: Option<DateTime<Utc>>,
    /// Last time a search returned it (or a refresh confirmed it open).
    pub last_seen_at: Option<DateTime<Utc>>,
    pub mark: IssueMark,
    /// The repository's metadata, when stored.
    pub repo: Option<Repo>,
}

impl Contribution {
    pub fn kinds(&self) -> Vec<LabelKind> {
        let mut kinds: Vec<LabelKind> = self
            .issue
            .labels
            .iter()
            .filter_map(|l| LabelKind::of(l))
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        kinds
    }

    /// The repository's primary language: from its metadata, else from
    /// the search that found the issue.
    pub fn repo_language(&self) -> Option<&str> {
        self.repo
            .as_ref()
            .and_then(|r| r.language.as_deref())
            .or(self.language.as_deref())
    }

    pub fn saved(&self) -> bool {
        self.mark.mark == Some(Mark::Saved)
    }

    pub fn dismissed(&self) -> bool {
        self.mark.mark == Some(Mark::Dismissed)
    }
}

/// A technology of yours, for matching.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileTech {
    pub id: String,
    pub name: String,
    pub recurrent: bool,
    pub emerging: bool,
    /// Repositories where it is detected.
    pub repos: usize,
}

/// What matching uses from My Projects: languages by share of code,
/// detected technologies and your topics.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MatchProfile {
    /// Name and thousandths of your code, largest first.
    pub languages: Vec<(String, u32)>,
    pub techs: Vec<ProfileTech>,
    /// Topics of your own repositories, lowercase.
    pub topics: BTreeSet<String>,
}

impl MatchProfile {
    pub fn build(stack: &StackProfile, projects: &[Project]) -> Self {
        Self {
            languages: stack
                .languages
                .iter()
                .filter(|l| l.permille >= tech::MIN_LANGUAGE_PERMILLE)
                .map(|l| (l.name.clone(), l.permille))
                .collect(),
            techs: stack
                .technologies
                .iter()
                .filter(|t| t.kind != TechKind::Language && !t.detected_in.is_empty())
                .map(|t| ProfileTech {
                    id: t.id.clone(),
                    name: t.name.clone(),
                    recurrent: stack.recurrent.contains(&t.id),
                    emerging: stack.emerging.contains(&t.id),
                    repos: t.detected_in.len(),
                })
                .collect(),
            topics: projects
                .iter()
                .filter(|p| !p.repo.fork)
                .flat_map(|p| p.repo.topics.iter().map(|t| t.to_lowercase()))
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.languages.is_empty() && self.techs.is_empty() && self.topics.is_empty()
    }

    /// Position (0 = largest) and share of a language of yours.
    pub fn language(&self, name: &str) -> Option<(usize, u32)> {
        self.languages
            .iter()
            .position(|(l, _)| l.eq_ignore_ascii_case(name))
            .map(|i| (i, self.languages[i].1))
    }

    pub fn knows_language(&self, name: &str) -> bool {
        self.language(name).is_some()
    }

    /// Your technology a word (topic, label) names, through the catalog's
    /// names and aliases.
    pub fn tech_for(&self, word: &str) -> Option<&ProfileTech> {
        let id = tech::lookup(word)?.id;
        self.techs.iter().find(|t| t.id == id)
    }

    /// Your language a word (topic, label) names.
    pub fn language_for(&self, word: &str) -> Option<&str> {
        let name = tech::lookup(word).map_or(word, |t| t.name);
        self.languages
            .iter()
            .find(|(l, _)| l.eq_ignore_ascii_case(name))
            .map(|(l, _)| l.as_str())
    }

    /// Languages to search, largest first.
    pub fn search_languages(&self) -> Vec<&str> {
        self.languages
            .iter()
            .map(|(l, _)| l.as_str())
            .filter(|l| !matches!(*l, "HTML" | "CSS" | "Shell" | "Dockerfile" | "Makefile"))
            .take(QUERY_LANGUAGES)
            .collect()
    }
}

/// Points per factor. The total is a sum, not a percentage.
pub mod points {
    pub const LANGUAGE_TOP: i32 = 25;
    pub const LANGUAGE: i32 = 15;
    pub const TECH_RECURRENT: i32 = 15;
    pub const TECH_EMERGING: i32 = 10;
    pub const TECH: i32 = 8;
    /// Technologies count at most this much together.
    pub const TECH_MAX: i32 = 30;
    pub const TOPIC: i32 = 5;
    pub const TOPIC_MAX: i32 = 10;
    pub const GOOD_FIRST_ISSUE: i32 = 15;
    pub const HELP_WANTED: i32 = 10;
    pub const UNASSIGNED: i32 = 10;
    pub const REPO_ACTIVE: i32 = 10;
    pub const REPO_OCCASIONAL: i32 = 4;
    pub const FOLLOWING: i32 = 10;
    pub const STARRED: i32 = 5;
    pub const FRESH: i32 = 5;
    /// Updated within this many days counts as fresh.
    pub const FRESH_DAYS: i64 = 14;
}

/// One reason, with its points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Factor {
    pub points: i32,
    pub text: String,
}

/// The score of an opportunity and why.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Match {
    pub points: i32,
    pub factors: Vec<Factor>,
    /// Your technologies it matches (languages included).
    pub techs: Vec<String>,
    /// At least one language, technology or topic factor.
    pub tech_match: bool,
    /// Facts that matter but earn nothing (assigned, archived…).
    pub notes: Vec<String>,
}

/// Your relation to the issue's repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Relation {
    pub following: bool,
    pub starred: bool,
}

impl Match {
    fn add(&mut self, points: i32, text: String) {
        self.points += points;
        self.factors.push(Factor { points, text });
    }
}

/// Scores an opportunity with the fixed [`points`] table.
pub fn score(
    c: &Contribution,
    profile: &MatchProfile,
    relation: Relation,
    now: DateTime<Utc>,
) -> Match {
    let mut m = Match::default();
    stack_factors(c, profile, &mut m);
    m.tech_match = !m.factors.is_empty();
    state_factors(c, relation, now, &mut m);
    m
}

/// Language, technologies and topics shared with your repositories.
fn stack_factors(c: &Contribution, profile: &MatchProfile, m: &mut Match) {
    use points as p;
    let mut techs = BTreeSet::new();
    if let Some(lang) = c.repo_language()
        && let Some((rank, permille)) = profile.language(lang)
    {
        let share = format!("{}.{}%", permille / 10, permille % 10);
        let pts = if rank < 3 {
            p::LANGUAGE_TOP
        } else {
            p::LANGUAGE
        };
        m.add(pts, format!("written in {lang}: {share} of your code"));
        techs.insert(lang.to_owned());
    }
    // Topics of the repository and labels of the issue that name one of
    // your technologies.
    let mut words: Vec<&str> = c.issue.labels.iter().map(String::as_str).collect();
    if let Some(r) = &c.repo {
        words.extend(r.topics.iter().map(String::as_str));
    }
    let mut tech_points = 0;
    let mut seen = BTreeSet::new();
    for word in &words {
        let Some(t) = profile.tech_for(word) else {
            continue;
        };
        if !seen.insert(t.id.clone()) {
            continue;
        }
        let (pts, why) = if t.recurrent {
            (
                p::TECH_RECURRENT,
                format!("in {} of your repositories", t.repos),
            )
        } else if t.emerging {
            (
                p::TECH_EMERGING,
                "new in your recent repositories".to_owned(),
            )
        } else {
            (p::TECH, "in one of your repositories".to_owned())
        };
        let pts = pts.min(p::TECH_MAX - tech_points);
        if pts <= 0 {
            break;
        }
        tech_points += pts;
        m.add(pts, format!("uses {} ({why})", t.name));
        techs.insert(t.name.clone());
    }
    if let Some(r) = &c.repo {
        let shared: Vec<&str> = r
            .topics
            .iter()
            .filter(|t| profile.topics.contains(&t.to_lowercase()))
            .filter(|t| profile.tech_for(t).is_none())
            .map(String::as_str)
            .collect();
        if !shared.is_empty() {
            let n = i32::try_from(shared.len()).unwrap_or(i32::MAX);
            m.add(
                p::TOPIC.saturating_mul(n).min(p::TOPIC_MAX),
                format!(
                    "shares topics with your repositories: {}",
                    shared.join(", ")
                ),
            );
        }
    }
    m.techs = techs.into_iter().collect();
}

/// Labels, assignment, the project's activity, your relation to it and
/// freshness.
fn state_factors(c: &Contribution, relation: Relation, now: DateTime<Utc>, m: &mut Match) {
    use points as p;
    for kind in c.kinds() {
        let pts = match kind {
            LabelKind::GoodFirstIssue => p::GOOD_FIRST_ISSUE,
            LabelKind::HelpWanted => p::HELP_WANTED,
        };
        m.add(pts, format!("labeled \"{}\" by the project", kind.label()));
    }
    if c.issue.assignees == 0 {
        m.add(p::UNASSIGNED, "nobody is assigned".into());
    } else {
        let who = if c.issue.assignees == 1 {
            "person"
        } else {
            "people"
        };
        m.notes
            .push(format!("assigned to {} {who}", c.issue.assignees));
    }
    if let Some(r) = &c.repo {
        match Pulse::of(r, None, now) {
            Pulse::VeryActive | Pulse::Active => {
                m.add(
                    p::REPO_ACTIVE,
                    "the project had a push in the last 30 days".into(),
                );
            }
            Pulse::Occasional => m.add(
                p::REPO_OCCASIONAL,
                "the project had a push in the last 6 months".into(),
            ),
            Pulse::Inactive => m
                .notes
                .push("the project has had no push for more than 6 months".into()),
            Pulse::Archived => m.notes.push("the project is archived".into()),
        }
    }
    if relation.following {
        m.add(p::FOLLOWING, "you follow the project".into());
    } else if relation.starred {
        m.add(p::STARRED, "you starred the project".into());
    }
    if let Some(t) = c.issue.updated_at
        && now - t <= Duration::days(p::FRESH_DAYS)
    {
        m.add(p::FRESH, format!("updated {}", ago(t, now)));
    }
}

/// One search to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueQuery {
    /// The query text (also identifies it).
    pub q: String,
    pub kind: LabelKind,
    /// Set for language searches.
    pub language: Option<String>,
}

fn quoted(value: &str) -> String {
    if value.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        value.to_lowercase()
    } else {
        format!("\"{}\"", value.replace('"', ""))
    }
}

/// The searches of one sync, most specific first: your followed and
/// starred projects (`repo:` batches), then your main languages. At most
/// [`MAX_QUERIES`]; each under [`MAX_QUERY_CHARS`].
pub fn plan(profile: &MatchProfile, repos: &[&str]) -> Vec<IssueQuery> {
    let mut out = Vec::new();
    let mut batches: Vec<Vec<&str>> = Vec::new();
    for repo in repos {
        let valid = repo.split('/').count() == 2
            && repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
        if !valid {
            continue;
        }
        let fits = batches.last().is_some_and(|b| {
            let len: usize = b.iter().map(|r| r.len() + 6).sum::<usize>() + repo.len() + 6;
            b.len() < REPO_BATCH && BASE_QUERY.len() + 30 + len < MAX_QUERY_CHARS
        });
        if fits {
            batches.last_mut().expect("checked").push(repo);
        } else if batches.len() < REPO_BATCHES {
            batches.push(vec![repo]);
        } else {
            break;
        }
    }
    for batch in &batches {
        let repos: Vec<String> = batch.iter().map(|r| format!("repo:{r}")).collect();
        for kind in LabelKind::ALL {
            out.push(IssueQuery {
                q: format!(
                    "{BASE_QUERY} label:\"{}\" {}",
                    kind.label(),
                    repos.join(" ")
                ),
                kind,
                language: None,
            });
        }
    }
    for lang in profile.search_languages() {
        for kind in LabelKind::ALL {
            out.push(IssueQuery {
                q: format!(
                    "{BASE_QUERY} label:\"{}\" language:{}",
                    kind.label(),
                    quoted(lang)
                ),
                kind,
                language: Some(lang.to_owned()),
            });
        }
    }
    out.truncate(MAX_QUERIES);
    out
}

/// List order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContribSort {
    #[default]
    Score,
    Updated,
    Created,
    Repo,
}

impl ContribSort {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Score => "match",
            Self::Updated => "updated",
            Self::Created => "created",
            Self::Repo => "repository",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Score => Self::Updated,
            Self::Updated => Self::Created,
            Self::Created => Self::Repo,
            Self::Repo => Self::Score,
        }
    }
}

/// Sorts scored opportunities; ties by most recently updated.
pub fn sort(list: &mut [(&Contribution, &Match)], order: ContribSort) {
    use std::cmp::Reverse;
    let id = |c: &Contribution| (c.issue.repo.to_lowercase(), c.issue.number);
    match order {
        ContribSort::Score => list
            .sort_by_cached_key(|(c, m)| (Reverse(m.points), Reverse(c.issue.updated_at), id(c))),
        ContribSort::Updated => {
            list.sort_by_cached_key(|(c, _)| (Reverse(c.issue.updated_at), id(c)));
        }
        ContribSort::Created => {
            list.sort_by_cached_key(|(c, _)| (Reverse(c.issue.created_at), id(c)));
        }
        ContribSort::Repo => list.sort_by_cached_key(|(c, _)| id(c)),
    }
}

/// `is:` states of the Contributions list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContribIs {
    Unassigned,
    Kind(LabelKind),
    Saved,
    Dismissed,
    Noted,
    /// Matches your languages, technologies or topics.
    Match,
    Following,
    Starred,
    Pulse(Pulse),
}

impl ContribIs {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "unassigned" | "free" | "libre" => Self::Unassigned,
            "gfi" | "good-first-issue" | "good first issue" | "first" => {
                Self::Kind(LabelKind::GoodFirstIssue)
            }
            "help-wanted" | "help wanted" | "help" => Self::Kind(LabelKind::HelpWanted),
            "saved" | "guardado" => Self::Saved,
            "dismissed" | "descartado" => Self::Dismissed,
            "noted" | "note" => Self::Noted,
            "match" | "compatible" | "stack" => Self::Match,
            "following" | "followed" => Self::Following,
            "starred" | "star" => Self::Starred,
            other => Self::Pulse(Pulse::parse(other)?),
        })
    }
}

/// Parsed Contributions search: words and `tech:`/`title:`/`desc:` as in
/// the feed, plus `owner:`, `repo:`, `label:`, `lang:`, `updated:7d`,
/// `created:30d` and `is:` (`unassigned`, `gfi`, `help-wanted`, `saved`,
/// `dismissed`, `noted`, `match`, `following`, `starred`, or the
/// project's activity class).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContribFilter {
    pub search: Search,
    pub is: Vec<ContribIs>,
    pub owner: Vec<String>,
    pub repo: Vec<String>,
    pub label: Vec<String>,
    pub lang: Vec<String>,
    pub updated_days: Option<i64>,
    pub created_days: Option<i64>,
}

impl ContribFilter {
    pub fn parse(input: &str) -> Self {
        let known = [
            "is", "owner", "repo", "label", "lang", "language", "updated", "created",
        ];
        let (found, rest) = qualifiers::split(input, &known);
        let mut f = Self {
            search: Search::parse(&rest),
            ..Self::default()
        };
        for q in found {
            match q.key.as_str() {
                "is" => {
                    if let Some(is) = ContribIs::parse(&q.value) {
                        f.is.push(is);
                    }
                }
                "owner" => f.owner.push(q.value),
                "repo" => f.repo.push(q.value),
                "label" => f.label.push(q.value),
                "updated" => f.updated_days = qualifiers::days(&q.value),
                "created" => f.created_days = qualifiers::days(&q.value),
                _ => f.lang.push(q.value),
            }
        }
        f
    }

    /// Whether the list should show dismissed opportunities.
    pub fn wants_dismissed(&self) -> bool {
        self.is.contains(&ContribIs::Dismissed)
    }

    pub fn matches(
        &self,
        c: &Contribution,
        m: &Match,
        relation: Relation,
        now: DateTime<Utc>,
    ) -> bool {
        let i = &c.issue;
        let within = |t: Option<DateTime<Utc>>, days: Option<i64>| {
            days.is_none_or(|d| t.is_some_and(|t| now - t <= Duration::days(d)))
        };
        let lang = c.repo_language().unwrap_or("").to_lowercase();
        self.owner.iter().all(|o| i.owner().eq_ignore_ascii_case(o))
            && self.repo.iter().all(|r| {
                i.repo.eq_ignore_ascii_case(r)
                    || (!r.contains('/') && i.repo.to_lowercase().ends_with(&format!("/{r}")))
            })
            && self.label.iter().all(|wanted| {
                i.labels
                    .iter()
                    .any(|l| normalize_label(l).contains(&normalize_label(wanted)))
            })
            && self.lang.iter().all(|l| *l == lang)
            && within(i.updated_at, self.updated_days)
            && within(i.created_at, self.created_days)
            && self.is.iter().all(|is| match is {
                ContribIs::Unassigned => i.assignees == 0,
                ContribIs::Kind(k) => c.kinds().contains(k),
                ContribIs::Saved => c.saved(),
                ContribIs::Dismissed => c.dismissed(),
                ContribIs::Noted => c.mark.note.is_some(),
                ContribIs::Match => m.tech_match,
                ContribIs::Following => relation.following,
                ContribIs::Starred => relation.starred,
                ContribIs::Pulse(p) => c
                    .repo
                    .as_ref()
                    .is_some_and(|r| Pulse::of(r, None, now) == *p),
            })
            && self.search.terms.iter().all(|t| {
                let mut texts = match t.field {
                    Some(SearchField::Title) => vec![i.title.clone()],
                    Some(SearchField::Description) => i.excerpt.clone().into_iter().collect(),
                    Some(SearchField::Tag) => i.labels.clone(),
                    Some(SearchField::Tech) => m.techs.clone(),
                    _ => {
                        let mut v = vec![i.title.clone(), i.repo.clone()];
                        v.extend(i.excerpt.clone());
                        v.extend(i.labels.iter().cloned());
                        v.extend(m.techs.iter().cloned());
                        v.extend(c.mark.note.clone());
                        v
                    }
                };
                if t.field == Some(SearchField::Tech) {
                    texts.extend(c.repo_language().map(str::to_owned));
                    if let Some(r) = &c.repo {
                        texts.extend(r.topics.iter().cloned());
                    }
                }
                term_matches_in(t, &texts)
            })
    }
}

/// Whether an issue still belongs in the list: open, not an excluded
/// label, from a repository that is not archived.
pub fn listable(c: &Contribution) -> bool {
    c.issue.open
        && !c.issue.labels.iter().any(|l| excluded_label(l))
        && !c.repo.as_ref().is_some_and(|r| r.archived)
}

/// "opened 3 weeks ago · 4 comments · unassigned".
pub fn facts(c: &Contribution, now: DateTime<Utc>) -> String {
    let i = &c.issue;
    let mut parts = Vec::new();
    if let Some(t) = i.created_at {
        parts.push(format!("opened {}", ago(t, now)));
    }
    parts.push(format!(
        "{} comment{}",
        i.comments,
        if i.comments == 1 { "" } else { "s" }
    ));
    parts.push(if i.assignees == 0 {
        "unassigned".into()
    } else {
        "assigned".into()
    });
    parts.join(" · ")
}

/// Repositories with an activity check for issue search, in priority
/// order: followed, then starred and active.
pub fn search_repos(repos: &[super::oss::OssRepo], now: DateTime<Utc>) -> Vec<&str> {
    let mut followed: Vec<&super::oss::OssRepo> = repos
        .iter()
        .filter(|r| r.following() && !r.repo.archived)
        .collect();
    followed.sort_by_key(|r| std::cmp::Reverse(r.repo.pushed_at));
    let mut starred: Vec<&super::oss::OssRepo> = repos
        .iter()
        .filter(|r| r.starred && r.tracking.track.is_none())
        .filter(|r| activity::days_since_push(&r.repo, now).is_some_and(|d| d <= 90))
        .filter(|r| !r.repo.archived)
        .collect();
    starred.sort_by_key(|r| std::cmp::Reverse(r.repo.pushed_at));
    followed
        .into_iter()
        .chain(starred)
        .map(|r| r.repo.full_name.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::oss::{OssRepo, Track};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn profile() -> MatchProfile {
        MatchProfile {
            languages: vec![
                ("Rust".into(), 700),
                ("TypeScript".into(), 200),
                ("Python".into(), 60),
                ("Go".into(), 40),
            ],
            techs: vec![
                ProfileTech {
                    id: "tokio".into(),
                    name: "Tokio".into(),
                    recurrent: true,
                    repos: 3,
                    ..ProfileTech::default()
                },
                ProfileTech {
                    id: "react".into(),
                    name: "React".into(),
                    emerging: true,
                    repos: 1,
                    ..ProfileTech::default()
                },
            ],
            topics: ["cli".to_owned()].into(),
        }
    }

    fn contribution(labels: &[&str], lang: Option<&str>) -> Contribution {
        Contribution {
            issue: Issue {
                id: 1,
                number: 7,
                repo: "tokio-rs/axum".into(),
                title: "Document the router".into(),
                url: "https://github.com/tokio-rs/axum/issues/7".into(),
                labels: labels.iter().map(|s| (*s).to_owned()).collect(),
                open: true,
                created_at: Some(now() - Duration::days(20)),
                updated_at: Some(now() - Duration::days(2)),
                ..Issue::default()
            },
            language: lang.map(str::to_owned),
            ..Contribution::default()
        }
    }

    #[test]
    fn labels_are_recognized_in_common_spellings() {
        assert_eq!(
            LabelKind::of("Good First Issue"),
            Some(LabelKind::GoodFirstIssue)
        );
        assert_eq!(
            LabelKind::of("E-easy: good-first-issue"),
            Some(LabelKind::GoodFirstIssue)
        );
        assert_eq!(
            LabelKind::of("status: help wanted"),
            Some(LabelKind::HelpWanted)
        );
        assert_eq!(LabelKind::of("bug"), None);
        assert!(excluded_label("Won't Fix"));
        assert!(excluded_label("duplicate"));
        assert!(!excluded_label("bug"));
    }

    #[test]
    fn score_explains_every_point_and_is_not_a_percentage() {
        let mut c = contribution(&["good first issue", "tokio"], Some("Rust"));
        c.repo = Some(Repo {
            full_name: "tokio-rs/axum".into(),
            pushed_at: Some(now() - Duration::days(3)),
            topics: vec!["cli".into(), "react".into()],
            ..Repo::default()
        });
        let m = score(
            &c,
            &profile(),
            Relation {
                following: true,
                starred: true,
            },
            now(),
        );
        let total: i32 = m.factors.iter().map(|f| f.points).sum();
        assert_eq!(m.points, total, "the score is the sum of its reasons");
        assert_eq!(
            m.points,
            points::LANGUAGE_TOP
                + points::TECH_RECURRENT
                + points::TECH_EMERGING
                + points::TOPIC
                + points::GOOD_FIRST_ISSUE
                + points::UNASSIGNED
                + points::REPO_ACTIVE
                + points::FOLLOWING
                + points::FRESH
        );
        assert!(m.tech_match);
        assert_eq!(m.techs, ["React", "Rust", "Tokio"]);
        assert!(m.factors[0].text.contains("70.0% of your code"));
        assert!(m.factors.iter().all(|f| !f.text.contains("experience")));
    }

    #[test]
    fn without_a_stack_match_only_labels_and_state_count() {
        let mut c = contribution(&["help wanted"], Some("Haskell"));
        c.issue.assignees = 1;
        c.issue.updated_at = Some(now() - Duration::days(60));
        let m = score(&c, &profile(), Relation::default(), now());
        assert!(!m.tech_match);
        assert_eq!(m.points, points::HELP_WANTED);
        assert_eq!(m.notes, ["assigned to 1 person"]);
    }

    #[test]
    fn archived_and_inactive_projects_are_noted_not_rewarded() {
        let mut c = contribution(&["help wanted"], None);
        c.repo = Some(Repo {
            pushed_at: Some(now() - Duration::days(400)),
            ..Repo::default()
        });
        let m = score(&c, &MatchProfile::default(), Relation::default(), now());
        assert_eq!(
            m.points,
            points::HELP_WANTED + points::UNASSIGNED + points::FRESH
        );
        assert!(m.notes[0].contains("no push"));
        c.repo.as_mut().unwrap().archived = true;
        assert!(!listable(&c), "archived projects are left out");
        let mut dup = contribution(&["duplicate"], None);
        assert!(!listable(&dup));
        dup.issue.labels.clear();
        dup.issue.open = false;
        assert!(!listable(&dup), "closed issues are left out");
    }

    #[test]
    fn plan_batches_repositories_then_languages_within_limits() {
        let repos = [
            "tokio-rs/axum",
            "serde-rs/serde",
            "bad repo/name",
            "a/b",
            "c/d",
            "e/f",
            "g/h",
            "i/j",
            "k/l",
            "m/n",
            "o/p",
            "q/r",
            "s/t",
            "u/v",
        ];
        let plan = plan(&profile(), &repos);
        assert_eq!(plan.len(), MAX_QUERIES);
        assert!(plan.iter().all(|q| q.q.len() < MAX_QUERY_CHARS));
        assert!(plan.iter().all(|q| q.q.starts_with(BASE_QUERY)));
        assert!(plan.iter().all(|q| !q.q.contains("bad repo")));
        assert!(plan[0].q.contains("repo:tokio-rs/axum"));
        assert!(plan[0].q.contains("label:\"good first issue\""));
        assert!(plan[1].q.contains("label:\"help wanted\""));
        let langs: Vec<&str> = plan.iter().filter_map(|q| q.language.as_deref()).collect();
        assert_eq!(langs, ["Rust", "Rust", "TypeScript", "TypeScript"]);
        // Without projects, languages only (up to three).
        let only = super::plan(&profile(), &[]);
        assert_eq!(only.len(), 6);
        assert!(only[4].q.ends_with("language:python"));
    }

    #[test]
    fn filters_cover_owner_repo_label_language_dates_and_states() {
        let profile = profile();
        let mut a = contribution(&["good first issue"], Some("Rust"));
        a.mark.mark = Some(Mark::Saved);
        let mut b = contribution(&["help wanted"], Some("Go"));
        b.issue.repo = "golang/go".into();
        b.issue.assignees = 1;
        b.issue.updated_at = Some(now() - Duration::days(40));
        let all = [a, b];
        let hits = |q: &str| -> Vec<&str> {
            let f = ContribFilter::parse(q);
            all.iter()
                .filter(|c| {
                    let m = score(c, &profile, Relation::default(), now());
                    f.matches(c, &m, Relation::default(), now())
                })
                .map(|c| c.issue.repo.as_str())
                .collect()
        };
        assert_eq!(hits("owner:Tokio-rs"), ["tokio-rs/axum"]);
        assert_eq!(hits("repo:go"), ["golang/go"]);
        assert_eq!(hits("label:\"help wanted\""), ["golang/go"]);
        assert_eq!(hits("lang:rust"), ["tokio-rs/axum"]);
        assert_eq!(hits("updated:7d"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:unassigned"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:gfi"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:saved"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:match"), ["tokio-rs/axum", "golang/go"]);
        assert_eq!(hits("tech:rust router"), ["tokio-rs/axum"]);
        assert!(ContribFilter::parse("is:dismissed").wants_dismissed());
    }

    #[test]
    fn search_repos_put_followed_first_and_skip_quiet_starred() {
        let mk = |name: &str, pushed: i64, track: Option<Track>| OssRepo {
            repo: Repo {
                full_name: name.into(),
                pushed_at: Some(now() - Duration::days(pushed)),
                ..Repo::default()
            },
            starred: true,
            tracking: crate::github::oss::Tracking {
                track,
                ..Default::default()
            },
            ..OssRepo::default()
        };
        let repos = [
            mk("star/recent", 5, None),
            mk("star/old", 300, None),
            mk("follow/old", 300, Some(Track::Following)),
            mk("x/ignored", 1, Some(Track::Ignored)),
        ];
        assert_eq!(search_repos(&repos, now()), ["follow/old", "star/recent"]);
    }
}
