//! Open Source: projects you star on GitHub and projects you follow in
//! SENTRI, with verifiable activity signals and rule-based suggestions.
//!
//! Activity is judged by the last **push** (code reaching the repository),
//! not `updated_at`, which also changes when someone stars the project or
//! edits its description. No state means "finished" or "abandoned": a
//! project without pushes may simply be stable.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::activity::{self, ACTIVE_DAYS, OCCASIONAL_DAYS};
use super::contrib::{Contribution, MatchProfile};
use super::filter::term_matches_in;
use super::insights::{MAX_PER_RULE, Recommendation, Rule};
use super::qualifiers;
use super::repo::{Release, Repo};
use crate::search::{Search, SearchField};

/// Pushed within this many days, with steady commits: very active.
pub const VERY_ACTIVE_DAYS: i64 = 7;
/// Commits by all authors in the last 4 weeks that count as steady.
pub const VERY_ACTIVE_COMMITS: u32 = 12;
/// Window of the issue and pull request counts.
pub const RECENT_DAYS: u32 = 90;
/// Releases needed before a cadence is shown.
pub const CADENCE_MIN_RELEASES: usize = 3;
/// A release this recent is news for a project you follow.
pub const NEW_RELEASE_DAYS: i64 = 14;
/// At most this many Open Source suggestions.
pub const MAX_SUGGESTIONS: usize = 12;

/// Issues and pull requests updated in the last [`RECENT_DAYS`], from one
/// page of `GET /repos/{repo}/issues?state=all&since=…`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RecentActivity {
    pub days: u32,
    pub issues_opened: u32,
    pub issues_closed: u32,
    pub pulls_opened: u32,
    pub pulls_merged: u32,
    /// Distinct people who opened those issues and pull requests.
    pub people: u32,
    /// The page was full (100 items): counts are lower bounds.
    pub capped: bool,
}

/// What a refresh of one project found (a few requests, repeated rarely).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RepoActivity {
    pub checked_at: Option<DateTime<Utc>>,
    /// The project's `pushed_at` when checked.
    pub pushed_at: Option<DateTime<Utc>>,
    /// Latest releases, newest first.
    pub releases: Vec<Release>,
    /// Commits per week by all authors, 52 weeks, oldest first; `None`
    /// while GitHub computes them.
    pub weekly_commits: Option<Vec<u32>>,
    pub recent: Option<RecentActivity>,
}

impl RepoActivity {
    pub fn commits_in(&self, weeks: usize) -> Option<u32> {
        let weekly = self.weekly_commits.as_ref()?;
        Some(weekly.iter().rev().take(weeks).sum())
    }

    /// The newest published release (pre-releases included, marked).
    pub fn latest_release(&self) -> Option<&Release> {
        self.releases
            .iter()
            .filter(|r| r.published_at.is_some())
            .max_by_key(|r| r.published_at)
    }
}

/// Your choice about a project, kept only in SENTRI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Track {
    Following,
    /// Not interested: hidden from suggestions.
    Ignored,
}

impl Track {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Following => "following",
            Self::Ignored => "ignored",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "following" => Some(Self::Following),
            "ignored" => Some(Self::Ignored),
            _ => None,
        }
    }
}

/// Personal tracking of one project.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Tracking {
    pub track: Option<Track>,
    pub note: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// A project in the Open Source tab.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OssRepo {
    pub repo: Repo,
    /// Starred on GitHub at the last listing.
    pub starred: bool,
    pub starred_at: Option<DateTime<Utc>>,
    /// No longer in the star listing since then (the star was removed on
    /// GitHub); kept while followed or noted.
    pub unstarred_since: Option<DateTime<Utc>>,
    pub activity: Option<RepoActivity>,
    pub tracking: Tracking,
}

impl OssRepo {
    pub fn following(&self) -> bool {
        self.tracking.track == Some(Track::Following)
    }

    pub fn ignored(&self) -> bool {
        self.tracking.track == Some(Track::Ignored)
    }

    pub fn pulse(&self, now: DateTime<Utc>) -> Pulse {
        Pulse::of(&self.repo, self.activity.as_ref(), now)
    }

    /// Activity is older than the last push GitHub reported.
    pub fn activity_stale(&self) -> bool {
        self.activity
            .as_ref()
            .is_none_or(|a| a.pushed_at != self.repo.pushed_at)
    }
}

/// Activity classes, from the last push and recent commits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pulse {
    VeryActive,
    Active,
    Occasional,
    Inactive,
    Archived,
}

impl Pulse {
    pub const ALL: [Self; 5] = [
        Self::VeryActive,
        Self::Active,
        Self::Occasional,
        Self::Inactive,
        Self::Archived,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::VeryActive => "very active",
            Self::Active => "active",
            Self::Occasional => "occasional",
            Self::Inactive => "no recent activity",
            Self::Archived => "archived",
        }
    }

    /// The rule, as shown to the user.
    pub const fn criteria(self) -> &'static str {
        match self {
            Self::VeryActive => "push in the last 7 days and 12+ commits in 4 weeks",
            Self::Active => "push in the last 30 days",
            Self::Occasional => "last push 31–180 days ago",
            Self::Inactive => "no push for more than 180 days (it may just be stable)",
            Self::Archived => "archived on GitHub (read-only)",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().replace('-', "_").as_str() {
            "very_active" | "busy" => Some(Self::VeryActive),
            "active" | "activo" => Some(Self::Active),
            "occasional" | "ocasional" | "quiet" => Some(Self::Occasional),
            "inactive" | "stale" | "inactivo" => Some(Self::Inactive),
            "archived" | "archivado" => Some(Self::Archived),
            _ => None,
        }
    }

    /// "Very active" needs commit statistics; without them a recent push
    /// is only "active".
    pub fn of(repo: &Repo, activity: Option<&RepoActivity>, now: DateTime<Utc>) -> Self {
        if repo.archived {
            return Self::Archived;
        }
        let days = activity::days_since_push(repo, now).unwrap_or(i64::MAX);
        let commits = activity.and_then(|a| a.commits_in(4)).unwrap_or(0);
        if days <= VERY_ACTIVE_DAYS && commits >= VERY_ACTIVE_COMMITS {
            Self::VeryActive
        } else if days <= ACTIVE_DAYS {
            Self::Active
        } else if days <= OCCASIONAL_DAYS {
            Self::Occasional
        } else {
            Self::Inactive
        }
    }
}

/// How often stable releases come out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cadence {
    /// Stable releases measured.
    pub releases: usize,
    /// Median days between consecutive ones.
    pub median_days: i64,
}

/// Median gap between stable releases; `None` with fewer than
/// [`CADENCE_MIN_RELEASES`]. Pre-releases are left out.
pub fn cadence(releases: &[Release]) -> Option<Cadence> {
    let mut dates: Vec<DateTime<Utc>> = releases
        .iter()
        .filter(|r| !r.prerelease)
        .filter_map(|r| r.published_at)
        .collect();
    if dates.len() < CADENCE_MIN_RELEASES {
        return None;
    }
    dates.sort_unstable();
    let mut gaps: Vec<i64> = dates.windows(2).map(|w| (w[1] - w[0]).num_days()).collect();
    gaps.sort_unstable();
    Some(Cadence {
        releases: dates.len(),
        median_days: gaps[gaps.len() / 2],
    })
}

/// Release notes (Markdown) as one plain line of at most `max` characters.
pub fn plain_summary(markdown: &str, max: usize) -> Option<String> {
    let mut words = Vec::new();
    for line in markdown.lines() {
        let line = line
            .trim()
            .trim_start_matches(['#', '*', '-', '>', '+'])
            .trim();
        if line.is_empty() || line.starts_with("<!--") || line.starts_with("```") {
            continue;
        }
        words.extend(
            line.split_whitespace()
                .map(|w| w.replace(['*', '`'], ""))
                .map(|w| w.trim_matches('_').to_owned())
                .filter(|w| !w.is_empty()),
        );
        if words.len() > max {
            break;
        }
    }
    let text = crate::text::clean(&words.join(" "), max);
    (!text.is_empty()).then_some(text)
}

/// "3 days ago", "2 weeks ago", "5 months ago".
pub fn ago(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let days = (now - t).num_days().max(0);
    match days {
        0 => "today".into(),
        1 => "yesterday".into(),
        2..=13 => format!("{days} days ago"),
        14..=59 => format!("{} weeks ago", days / 7),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

/// The activity of a project in one line, for lists and suggestions.
pub fn activity_line(r: &OssRepo, now: DateTime<Utc>) -> String {
    let mut parts = Vec::new();
    match r.repo.pushed_at {
        Some(t) => parts.push(format!("push {}", ago(t, now))),
        None => parts.push("never pushed".into()),
    }
    if let Some(a) = &r.activity {
        if let Some(c) = a.commits_in(4) {
            parts.push(format!("{c} commits in 4 weeks"));
        }
        if let Some(t) = a.latest_release().and_then(|r| r.published_at) {
            parts.push(format!("release {}", ago(t, now)));
        }
    }
    parts.join(" · ")
}

/// List order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OssSort {
    /// Followed first, then by last push.
    #[default]
    Activity,
    /// Newest release first.
    Release,
    /// Most recently starred.
    Starred,
    Stars,
    Name,
}

impl OssSort {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Activity => "activity",
            Self::Release => "latest release",
            Self::Starred => "starred",
            Self::Stars => "stars",
            Self::Name => "name",
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Activity => Self::Release,
            Self::Release => Self::Starred,
            Self::Starred => Self::Stars,
            Self::Stars => Self::Name,
            Self::Name => Self::Activity,
        }
    }
}

pub fn sort(repos: &mut [&OssRepo], order: OssSort) {
    use std::cmp::Reverse;
    let name = |r: &OssRepo| r.repo.full_name.to_lowercase();
    let release = |r: &OssRepo| {
        r.activity
            .as_ref()
            .and_then(|a| a.latest_release())
            .and_then(|r| r.published_at)
    };
    match order {
        OssSort::Activity => repos.sort_by_cached_key(|r| {
            (
                !r.following(),
                Reverse(r.repo.pushed_at.filter(|_| !r.repo.archived)),
                name(r),
            )
        }),
        OssSort::Release => repos.sort_by_cached_key(|r| (Reverse(release(r)), name(r))),
        OssSort::Starred => repos.sort_by_cached_key(|r| (Reverse(r.starred_at), name(r))),
        OssSort::Stars => repos.sort_by_cached_key(|r| (Reverse(r.repo.stars), name(r))),
        OssSort::Name => repos.sort_by_cached_key(|r| name(r)),
    }
}

/// `is:` states of the Open Source list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OssIs {
    Pulse(Pulse),
    Following,
    Ignored,
    Starred,
    /// A release in the last 30 days.
    Released,
    /// Activity not checked yet, or older than the last push.
    Pending,
    Noted,
}

impl OssIs {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "following" | "followed" | "tracked" | "seguido" => Self::Following,
            "ignored" | "ignorado" => Self::Ignored,
            "starred" | "star" => Self::Starred,
            "released" | "release" => Self::Released,
            "pending" | "pendiente" => Self::Pending,
            "noted" | "note" => Self::Noted,
            other => Self::Pulse(Pulse::parse(other)?),
        })
    }
}

/// Parsed Open Source search: words and `tech:`/`tag:`/`desc:` as in the
/// feed, plus `owner:`, `lang:` and `is:` (`following`, `ignored`,
/// `starred`, `released`, `pending`, `noted`, or an activity class such as
/// `very-active`, `active`, `inactive`, `archived`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OssFilter {
    pub search: Search,
    pub is: Vec<OssIs>,
    pub owner: Vec<String>,
    pub lang: Vec<String>,
}

impl OssFilter {
    pub fn parse(input: &str) -> Self {
        let (found, rest) = qualifiers::split(input, &["is", "owner", "lang", "language"]);
        let mut f = Self {
            search: Search::parse(&rest),
            ..Self::default()
        };
        for q in found {
            match q.key.as_str() {
                "is" => match OssIs::parse(&q.value) {
                    Some(is) => f.is.push(is),
                    None => f.search = Search::parse(&format!("{rest} {}", q.value)),
                },
                "owner" => f.owner.push(q.value),
                _ => f.lang.push(q.value),
            }
        }
        f
    }

    pub fn matches(&self, r: &OssRepo, now: DateTime<Utc>) -> bool {
        let owner = r
            .repo
            .full_name
            .split('/')
            .next()
            .unwrap_or("")
            .to_lowercase();
        let lang = r.repo.language.as_deref().unwrap_or("").to_lowercase();
        self.owner.iter().all(|o| *o == owner)
            && self.lang.iter().all(|l| *l == lang)
            && self.is.iter().all(|is| match is {
                OssIs::Pulse(p) => r.pulse(now) == *p,
                OssIs::Following => r.following(),
                OssIs::Ignored => r.ignored(),
                OssIs::Starred => r.starred,
                OssIs::Released => r
                    .activity
                    .as_ref()
                    .and_then(|a| a.latest_release())
                    .and_then(|x| x.published_at)
                    .is_some_and(|t| now - t <= Duration::days(30)),
                OssIs::Pending => r.activity_stale(),
                OssIs::Noted => r.tracking.note.is_some(),
            })
            && self.search.terms.iter().all(|t| {
                let texts = match t.field {
                    Some(SearchField::Title) => vec![r.repo.full_name.clone()],
                    Some(SearchField::Description) => {
                        r.repo.description.clone().into_iter().collect()
                    }
                    Some(SearchField::Tag) => r.repo.topics.clone(),
                    Some(SearchField::Tech) => {
                        let mut v = r.repo.topics.clone();
                        v.extend(r.repo.language.clone());
                        v
                    }
                    _ => {
                        let mut v = vec![r.repo.full_name.clone()];
                        v.extend(r.repo.description.clone());
                        v.extend(r.repo.topics.iter().cloned());
                        v.extend(r.repo.language.clone());
                        v.extend(r.tracking.note.clone());
                        v
                    }
                };
                term_matches_in(t, &texts)
            })
    }
}

/// Technologies of a project that you also use: its language and its
/// topics, looked up in the technology catalog.
pub fn matching_techs(repo: &Repo, profile: &MatchProfile) -> Vec<String> {
    let mut out = BTreeSet::new();
    if let Some(lang) = &repo.language
        && profile.knows_language(lang)
    {
        out.insert(lang.clone());
    }
    for topic in &repo.topics {
        if let Some(t) = profile.tech_for(topic) {
            out.insert(t.name.clone());
        } else if let Some(lang) = profile.language_for(topic) {
            out.insert(lang.to_owned());
        }
    }
    out.into_iter().collect()
}

/// What the suggestions need besides the projects.
#[derive(Debug, Clone)]
pub struct OssContext<'a> {
    pub now: DateTime<Utc>,
    pub profile: &'a MatchProfile,
    /// Open, unassigned, not dismissed opportunities found by issue search.
    pub contributions: &'a [Contribution],
    /// Metadata of repositories seen in issue search (not starred).
    pub discovered: &'a [Repo],
}

/// What every rule reads.
struct Inputs<'a> {
    repos: &'a [OssRepo],
    ctx: &'a OssContext<'a>,
    /// Not ignored.
    visible: Vec<&'a OssRepo>,
    /// Open labeled issues per repository (lowercase `owner/name`).
    labeled: BTreeMap<String, Vec<&'a Contribution>>,
}

/// Suggestions about projects, from fixed rules. Popularity (stars) is
/// shown as a fact, never used as a reason. Ignored projects never appear.
pub fn suggest(repos: &[OssRepo], ctx: &OssContext<'_>) -> Vec<Recommendation> {
    let mut labeled: BTreeMap<String, Vec<&Contribution>> = BTreeMap::new();
    for c in ctx.contributions {
        labeled
            .entry(c.issue.repo.to_lowercase())
            .or_default()
            .push(c);
    }
    let inputs = Inputs {
        repos,
        ctx,
        visible: repos.iter().filter(|r| !r.ignored()).collect(),
        labeled,
    };
    let mut out = Vec::new();
    released(&inputs, &mut out);
    contribute(&inputs, &mut out);
    follow(&inputs, &mut out);
    quiet(&inputs, &mut out);
    explore(&inputs, &mut out);
    out.truncate(MAX_SUGGESTIONS);
    out
}

/// A followed project published a release.
fn released(i: &Inputs<'_>, out: &mut Vec<Recommendation>) {
    let now = i.ctx.now;
    let visible = &i.visible;
    let mut released: Vec<(&OssRepo, &Release)> = visible
        .iter()
        .filter(|r| r.following())
        .filter_map(|r| {
            let release = r.activity.as_ref()?.latest_release()?;
            let t = release.published_at?;
            (now - t <= Duration::days(NEW_RELEASE_DAYS)).then_some((*r, release))
        })
        .collect();
    released.sort_by_key(|(_, rel)| std::cmp::Reverse(rel.published_at));
    out.extend(released.into_iter().take(MAX_PER_RULE).map(|(r, rel)| {
        let when = rel.published_at.map_or_else(String::new, |t| ago(t, now));
        let mut evidence = vec![format!(
            "{}{} published {when}",
            rel.tag,
            if rel.prerelease { " (pre-release)" } else { "" }
        )];
        evidence.extend(rel.summary.clone());
        Recommendation {
            rule: Rule::Released,
            title: format!("{} published {}", r.repo.full_name, rel.tag),
            why: "You follow this project in SENTRI.".into(),
            evidence,
            action: "Read the release notes on GitHub (o).".into(),
            repo: Some(r.repo.full_name.clone()),
            search: None,
            techs: matching_techs(&r.repo, i.ctx.profile),
            activity: Some(activity_line(r, now)),
        }
    }));
}

/// Labeled issues open in a project you star or follow.
fn contribute(i: &Inputs<'_>, out: &mut Vec<Recommendation>) {
    let now = i.ctx.now;
    let visible = &i.visible;
    let labeled = &i.labeled;
    let mut contribute: Vec<(&OssRepo, &Vec<&Contribution>)> = visible
        .iter()
        .filter(|r| r.pulse(now) != Pulse::Archived)
        .filter_map(|r| Some((*r, labeled.get(&r.repo.full_name.to_lowercase())?)))
        .collect();
    contribute.sort_by_key(|(r, issues)| (!r.following(), std::cmp::Reverse(issues.len())));
    out.extend(
        contribute
            .into_iter()
            .take(MAX_PER_RULE)
            .map(|(r, issues)| {
                let n = issues.len();
                let mut labels: BTreeSet<&str> = BTreeSet::new();
                for c in issues {
                    labels.extend(c.kinds().iter().map(|k| k.label()));
                }
                Recommendation {
                    rule: Rule::Contribute,
                    title: format!(
                        "{n} open issue{} for contributors in {}",
                        if n == 1 { "" } else { "s" },
                        r.repo.full_name
                    ),
                    why: format!(
                        "You {} it, and its maintainers labeled issues for outside help.",
                        if r.following() { "follow" } else { "star" }
                    ),
                    evidence: vec![
                        format!(
                            "labels: {}",
                            labels.into_iter().collect::<Vec<_>>().join(", ")
                        ),
                        "unassigned at the last issue search".into(),
                    ],
                    action: "Press Enter to see them in Contributions.".into(),
                    repo: Some(r.repo.full_name.clone()),
                    search: None,
                    techs: matching_techs(&r.repo, i.ctx.profile),
                    activity: Some(activity_line(r, now)),
                }
            }),
    );
}

/// A starred project that fits your stack and is active.
fn follow(i: &Inputs<'_>, out: &mut Vec<Recommendation>) {
    let now = i.ctx.now;
    let visible = &i.visible;
    let mut follow: Vec<(&OssRepo, Vec<String>)> = visible
        .iter()
        .filter(|r| r.starred && r.tracking.track.is_none())
        .filter(|r| matches!(r.pulse(now), Pulse::VeryActive | Pulse::Active))
        .filter_map(|r| {
            let techs = matching_techs(&r.repo, i.ctx.profile);
            (!techs.is_empty()).then_some((*r, techs))
        })
        .collect();
    follow.sort_by_key(|(r, techs)| {
        (
            std::cmp::Reverse(techs.len()),
            r.pulse(now),
            std::cmp::Reverse(r.repo.pushed_at),
        )
    });
    out.extend(
        follow
            .into_iter()
            .take(MAX_PER_RULE)
            .map(|(r, techs)| Recommendation {
                rule: Rule::Follow,
                title: format!("Follow {}", r.repo.full_name),
                why: format!(
                    "You starred it, it is {}, and it uses technologies from your repositories.",
                    r.pulse(now).label()
                ),
                evidence: vec![
                    format!("{}: {}", r.pulse(now).label(), r.pulse(now).criteria()),
                    format!("matches your {}", techs.join(", ")),
                ],
                action: "Press s to follow it: its releases and issues come first.".into(),
                repo: Some(r.repo.full_name.clone()),
                search: None,
                techs,
                activity: Some(activity_line(r, now)),
            }),
    );
}

/// A followed project went quiet or was archived.
fn quiet(i: &Inputs<'_>, out: &mut Vec<Recommendation>) {
    let now = i.ctx.now;
    let visible = &i.visible;
    out.extend(
        visible
            .iter()
            .filter(|r| r.following())
            .filter(|r| matches!(r.pulse(now), Pulse::Inactive | Pulse::Archived))
            .take(MAX_PER_RULE)
            .map(|r| {
                let pulse = r.pulse(now);
                Recommendation {
                    rule: Rule::Quiet,
                    title: format!("{} is {}", r.repo.full_name, pulse.label()),
                    why: "You follow it, but it shows no recent development.".into(),
                    evidence: vec![format!("{}: {}", pulse.label(), pulse.criteria())],
                    action: "Keep following it, or press s to stop.".into(),
                    repo: Some(r.repo.full_name.clone()),
                    search: None,
                    techs: matching_techs(&r.repo, i.ctx.profile),
                    activity: Some(activity_line(r, now)),
                }
            }),
    );
}

/// Projects found through issue search that fit your stack.
fn explore(i: &Inputs<'_>, out: &mut Vec<Recommendation>) {
    let now = i.ctx.now;
    let labeled = &i.labeled;
    let repos = i.repos;
    let known: BTreeSet<String> = repos
        .iter()
        .map(|r| r.repo.full_name.to_lowercase())
        .collect();
    let mut explore: Vec<(&Repo, Vec<String>, usize)> = i
        .ctx
        .discovered
        .iter()
        .filter(|r| !r.archived && !known.contains(&r.full_name.to_lowercase()))
        .filter(|r| activity::days_since_push(r, now).is_some_and(|d| d <= ACTIVE_DAYS))
        .filter_map(|r| {
            let n = labeled.get(&r.full_name.to_lowercase())?.len();
            let techs = matching_techs(r, i.ctx.profile);
            (n >= 2 && !techs.is_empty()).then_some((r, techs, n))
        })
        .collect();
    explore.sort_by_key(|(r, techs, n)| {
        (
            std::cmp::Reverse(techs.len()),
            std::cmp::Reverse(*n),
            r.full_name.clone(),
        )
    });
    out.extend(
        explore
            .into_iter()
            .take(MAX_PER_RULE)
            .map(|(r, techs, n)| Recommendation {
                rule: Rule::Explore,
                title: format!("Explore {}", r.full_name),
                why: "Issue search found it: active, with several issues open for contributors."
                    .into(),
                evidence: vec![
                    format!("{n} labeled issues, unassigned at the last search"),
                    format!("matches your {}", techs.join(", ")),
                ],
                action: "Press Enter to see its issues, or o to open it.".into(),
                repo: Some(r.full_name.clone()),
                search: None,
                techs,
                activity: r.pushed_at.map(|t| format!("push {}", ago(t, now))),
            }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::contrib::{Issue, IssueMark};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn days_ago(d: i64) -> DateTime<Utc> {
        now() - Duration::days(d)
    }

    fn repo(name: &str, pushed: i64) -> Repo {
        Repo {
            id: i64::try_from(name.len()).unwrap(),
            name: name.rsplit('/').next().unwrap().into(),
            full_name: name.into(),
            html_url: format!("https://github.com/{name}"),
            language: Some("Rust".into()),
            pushed_at: Some(days_ago(pushed)),
            created_at: Some(days_ago(2000)),
            ..Repo::default()
        }
    }

    fn release(tag: &str, days: i64, pre: bool) -> Release {
        Release {
            tag: tag.into(),
            name: None,
            published_at: Some(days_ago(days)),
            prerelease: pre,
            url: None,
            summary: None,
        }
    }

    fn oss(name: &str, pushed: i64) -> OssRepo {
        OssRepo {
            repo: repo(name, pushed),
            starred: true,
            ..OssRepo::default()
        }
    }

    #[test]
    fn pulse_uses_push_and_commits_never_updated_at() {
        let mut r = repo("a/b", 3);
        r.updated_at = Some(now());
        assert_eq!(
            Pulse::of(&r, None, now()),
            Pulse::Active,
            "no stats: not very"
        );
        let busy = RepoActivity {
            weekly_commits: Some(vec![4; 52]),
            ..RepoActivity::default()
        };
        assert_eq!(Pulse::of(&r, Some(&busy), now()), Pulse::VeryActive);
        let mut old = repo("a/c", 400);
        old.updated_at = Some(now());
        assert_eq!(
            Pulse::of(&old, None, now()),
            Pulse::Inactive,
            "a star is not activity"
        );
        assert_eq!(Pulse::of(&repo("a/d", 90), None, now()), Pulse::Occasional);
        let mut archived = repo("a/e", 1);
        archived.archived = true;
        assert_eq!(Pulse::of(&archived, Some(&busy), now()), Pulse::Archived);
        assert!(Pulse::Inactive.criteria().contains("stable"));
    }

    #[test]
    fn cadence_needs_three_stable_releases() {
        assert_eq!(
            cadence(&[release("v1", 10, false), release("v2", 40, false)]),
            None
        );
        let c = cadence(&[
            release("v3", 10, false),
            release("v3-rc", 15, true),
            release("v2", 40, false),
            release("v1", 100, false),
        ])
        .unwrap();
        assert_eq!(c.releases, 3);
        assert_eq!(c.median_days, 60, "gaps 30 and 60, pre-release left out");
    }

    #[test]
    fn release_notes_become_one_plain_line() {
        let md = "## What's Changed\n\n* **Faster** `parse` by @dev\n<!-- hidden -->\n```rust\ncode\n```";
        assert_eq!(
            plain_summary(md, 80).unwrap(),
            "What's Changed Faster parse by @dev code"
        );
        assert_eq!(plain_summary("\n\n", 80), None);
    }

    #[test]
    fn filter_by_tracking_owner_language_and_pulse() {
        let mut followed = oss("tokio-rs/axum", 2);
        followed.tracking.track = Some(Track::Following);
        followed.tracking.note = Some("study the router".into());
        let mut ignored = oss("someone/old", 500);
        ignored.tracking.track = Some(Track::Ignored);
        ignored.repo.language = Some("Go".into());
        let all = [followed, ignored];
        let hits = |q: &str| -> Vec<&str> {
            let f = OssFilter::parse(q);
            all.iter()
                .filter(|r| f.matches(r, now()))
                .map(|r| r.repo.full_name.as_str())
                .collect()
        };
        assert_eq!(hits("is:following"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:ignored lang:go"), ["someone/old"]);
        assert_eq!(hits("owner:Tokio-rs"), ["tokio-rs/axum"]);
        assert_eq!(hits("is:inactive"), ["someone/old"]);
        assert_eq!(hits("router"), ["tokio-rs/axum"], "notes are searchable");
        assert_eq!(hits("is:active"), ["tokio-rs/axum"]);
    }

    fn profile() -> MatchProfile {
        MatchProfile {
            languages: vec![("Rust".into(), 800)],
            ..MatchProfile::default()
        }
    }

    fn issue(repo: &str, id: i64) -> Contribution {
        Contribution {
            issue: Issue {
                id,
                number: id.unsigned_abs(),
                repo: repo.into(),
                title: format!("issue {id}"),
                url: format!("https://github.com/{repo}/issues/{id}"),
                labels: vec!["good first issue".into()],
                open: true,
                ..Issue::default()
            },
            mark: IssueMark::default(),
            ..Contribution::default()
        }
    }

    #[test]
    fn suggestions_follow_rules_and_skip_ignored_projects() {
        let mut followed = oss("tokio-rs/axum", 2);
        followed.tracking.track = Some(Track::Following);
        followed.activity = Some(RepoActivity {
            releases: vec![release("v0.9.0", 3, false)],
            ..RepoActivity::default()
        });
        let candidate = oss("serde-rs/serde", 5);
        let mut ignored = oss("x/ignored", 1);
        ignored.tracking.track = Some(Track::Ignored);
        let mut quiet = oss("old/thing", 400);
        quiet.tracking.track = Some(Track::Following);
        let repos = [followed, candidate, ignored, quiet];
        let contributions = [issue("tokio-rs/axum", 1), issue("x/ignored", 2)];
        let profile = profile();
        let discovered = [];
        let recs = suggest(
            &repos,
            &OssContext {
                now: now(),
                profile: &profile,
                contributions: &contributions,
                discovered: &discovered,
            },
        );
        let rules: Vec<(Rule, &str)> = recs
            .iter()
            .map(|r| (r.rule, r.repo.as_deref().unwrap()))
            .collect();
        assert_eq!(
            rules,
            [
                (Rule::Released, "tokio-rs/axum"),
                (Rule::Contribute, "tokio-rs/axum"),
                (Rule::Follow, "serde-rs/serde"),
                (Rule::Quiet, "old/thing"),
            ]
        );
        assert!(recs.iter().all(|r| r.repo.as_deref() != Some("x/ignored")));
        let follow = &recs[2];
        assert_eq!(follow.techs, ["Rust"]);
        assert!(
            follow
                .activity
                .as_deref()
                .unwrap()
                .contains("push 5 days ago")
        );
        assert!(
            recs.iter()
                .all(|r| !r.why.contains("popular") && !r.why.contains("stars")),
            "popularity is never a reason"
        );
    }

    #[test]
    fn explore_needs_activity_two_issues_and_a_stack_match() {
        let profile = profile();
        let found = repo("new/project", 3);
        let other = repo("one/issue", 3);
        let contributions = [
            issue("new/project", 1),
            issue("new/project", 2),
            issue("one/issue", 3),
        ];
        let recs = suggest(
            &[],
            &OssContext {
                now: now(),
                profile: &profile,
                contributions: &contributions,
                discovered: &[found, other],
            },
        );
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].rule, Rule::Explore);
        assert_eq!(recs[0].repo.as_deref(), Some("new/project"));
    }
}
