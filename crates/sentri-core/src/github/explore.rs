//! Explore: open source projects you may not know yet.
//!
//! Three sources of evidence, all visible in the result: the stars a
//! project gained this week or month (GitHub Trending), what it shares with
//! one of your repositories (topics and frameworks), and what it shares with
//! your technologies and interests. Unlike [`super::oss::suggest`],
//! popularity counts here, because it is what these lists are about; every
//! point still has its reason.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::contrib::{Factor, Match, MatchProfile, points as shared};
use super::oss::OssRepo;
use super::repo::{Project, Repo};
use super::tech::{self, Confidence, TechKind};
use crate::profile::{Interest, contains_term};

/// Repository searches per sync, at most (GitHub allows 10 per minute
/// without a token).
pub const MAX_QUERIES: usize = 8;
/// Results asked per search.
pub const RESULTS_PER_QUERY: usize = 30;
/// Similar projects need at least this many stars and a push this recent.
pub const MIN_STARS: u64 = 10;
pub const PUSHED_WITHIN_DAYS: i64 = 180;
/// Your repositories without a push for longer are not compared.
pub const SEED_DAYS: i64 = 365;
/// Projects found by searches are kept this long without being found again.
pub const FOUND_DAYS: i64 = 14;
/// Shared weight needed to call a project similar to yours.
pub const MIN_SIMILARITY: i32 = 10;
/// "For you" shows at most this many, and per project of yours.
pub const FOR_YOU: usize = 40;
pub const FOR_YOU_PER_PROJECT: usize = 3;

/// Points of the Explore factors (languages and technologies use
/// [`super::contrib::points`]).
pub mod points {
    pub const SIMILAR_MAX: i32 = 40;
    pub const INTEREST: i32 = 10;
    pub const INTEREST_MAX: i32 = 20;
    /// Per topic that repeats in the projects you star or follow.
    pub const STARRED_TOPIC: i32 = 5;
    pub const STARRED_TOPICS_MAX: i32 = 15;
    /// Many people already use it.
    pub const ESTABLISHED: i32 = 5;
    pub const ESTABLISHED_STARS: u64 = 1000;
    pub const TREND_WEEK: i32 = 10;
    pub const TREND_MONTH: i32 = 5;
}

/// Topics that say how a repository is used, not what it is.
const GENERIC_TOPICS: &[&str] = &[
    "algorithms",
    "awesome",
    "beginner",
    "code",
    "course",
    "education",
    "exercises",
    "foss",
    "free",
    "github",
    "hacktoberfest",
    "learning",
    "library",
    "math",
    "open-source",
    "opensource",
    "personal",
    "portfolio",
    "productivity",
    "programming",
    "project",
    "software",
    "tool",
    "tools",
    "tutorial",
    "university",
];

/// Topics that describe a project but fit thousands of others.
const BROAD_TOPICS: &[&str] = &[
    "ai",
    "api",
    "app",
    "automation",
    "backend",
    "cli",
    "dashboard",
    "desktop",
    "frontend",
    "fullstack",
    "linux",
    "llm",
    "macos",
    "mobile",
    "self-hosted",
    "terminal",
    "web",
    "windows",
];

const DISTINCT: i32 = 8;
const BROAD: i32 = 5;
/// A technology you use in many repositories distinguishes none of them.
const COMMON: i32 = 3;
const COMMON_IN: usize = 3;
const SAME_LANGUAGE: i32 = 5;
/// A topic in this many projects you starred or follow is a taste of yours.
const TASTE_IN: usize = 3;

/// The window of GitHub Trending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Period {
    Week,
    Month,
}

impl Period {
    pub const ALL: [Self; 2] = [Self::Week, Self::Month];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Week => "this week",
            Self::Month => "this month",
        }
    }
}

/// A project of GitHub Trending. `repo.id` is 0: Trending does not say it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trend {
    pub repo: Repo,
    pub period: Period,
    /// Stars gained in the period.
    pub gained: u64,
}

/// A project a search found, with its topics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub repo: Repo,
    pub seen_at: DateTime<Utc>,
}

/// What characterizes one of your repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub project: String,
    pub language: Option<String>,
    /// Topics by weight, the most telling first.
    pub topics: Vec<SeedTopic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedTopic {
    /// As written in a `topic:` search.
    pub topic: String,
    pub weight: i32,
    /// A framework, library or database (else a subject such as `tui`).
    pub tech: bool,
}

/// What a project shares with one of yours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Similar {
    /// Your repository's name.
    pub project: String,
    pub shared: Vec<String>,
    pub weight: i32,
}

/// A project in Explore and why.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pick {
    pub repo: OssRepo,
    /// Stars gained, when it is in GitHub Trending.
    pub week: Option<u64>,
    pub month: Option<u64>,
    pub similar: Option<Similar>,
    pub score: Match,
}

impl Pick {
    pub const fn gained(&self, period: Period) -> Option<u64> {
        match period {
            Period::Week => self.week,
            Period::Month => self.month,
        }
    }
}

/// One spelling per technology: `drizzle-orm` and `drizzle` are the same.
fn key(topic: &str) -> String {
    let topic = topic.trim().to_lowercase();
    tech::lookup(&topic).map_or(topic, |t| t.id.to_owned())
}

/// The usual GitHub topic of a catalog technology.
fn topic_of(id: &str) -> &str {
    match id {
        "drizzle" => "drizzle-orm",
        "tailwind" => "tailwindcss",
        other => other,
    }
}

const fn telling(kind: TechKind) -> bool {
    matches!(
        kind,
        TechKind::Framework | TechKind::Library | TechKind::Database
    )
}

/// What to compare other projects with: your public repositories pushed in
/// the last year, most recent first. Private ones are left out, because
/// their topics would travel in the searches.
pub fn seeds(projects: &[Project], now: DateTime<Utc>) -> Vec<Seed> {
    let mut own: Vec<&Project> = projects
        .iter()
        .filter(|p| !p.repo.fork && !p.repo.private && !p.repo.archived)
        .filter(|p| p.missing_since.is_none())
        .filter(|p| {
            p.repo
                .last_push()
                .is_some_and(|t| now - t <= Duration::days(SEED_DAYS))
        })
        .collect();
    own.sort_by_key(|p| Reverse(p.repo.last_push()));
    let mut uses: HashMap<String, usize> = HashMap::new();
    for p in &own {
        let keys: BTreeSet<String> = p
            .repo
            .topics
            .iter()
            .map(|t| key(t))
            .chain(detected(p))
            .collect();
        for k in keys {
            *uses.entry(k).or_default() += 1;
        }
    }
    own.iter()
        .map(|p| seed(p, &uses))
        .filter(|s| !s.topics.is_empty())
        .collect()
}

fn detected(p: &Project) -> impl Iterator<Item = String> + '_ {
    p.technologies()
        .iter()
        .filter(|d| d.confidence == Confidence::Detected && telling(d.kind))
        .map(|d| d.id.clone())
}

fn seed(p: &Project, uses: &HashMap<String, usize>) -> Seed {
    let detected: BTreeSet<String> = detected(p).collect();
    let name = p.repo.name.to_lowercase();
    let mut topics: BTreeMap<String, SeedTopic> = BTreeMap::new();
    let written = p.repo.topics.iter().map(|t| t.to_lowercase());
    let found = detected.iter().map(|id| topic_of(id).to_owned());
    for topic in written.chain(found) {
        let k = key(&topic);
        let tech = tech::lookup(&topic);
        let weight = match tech {
            Some(t) if !telling(t.kind) => continue,
            None if GENERIC_TOPICS.contains(&topic.as_str()) => continue,
            Some(_) if uses.get(&k).is_some_and(|n| *n >= COMMON_IN) => COMMON,
            // Only named, or shared by very different projects.
            Some(t) if t.kind == TechKind::Database || !detected.contains(&k) => BROAD,
            None if BROAD_TOPICS.contains(&topic.as_str()) => BROAD,
            // You wrote it as a topic, or it names the repository.
            Some(_) if p.repo.topics.iter().any(|w| key(w) == k) => DISTINCT + 1,
            None if name.contains(topic.as_str()) => DISTINCT + 1,
            _ => DISTINCT,
        };
        topics.entry(k).or_insert(SeedTopic {
            topic,
            weight,
            tech: tech.is_some(),
        });
    }
    let mut topics: Vec<SeedTopic> = topics.into_values().collect();
    topics.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.topic.cmp(&b.topic)));
    Seed {
        project: p.repo.name.clone(),
        language: p.repo.language.clone(),
        topics,
    }
}

/// Searches for projects like yours: a subject with a framework (`tui` with
/// `ratatui`) per repository, then a second combination while there is room.
pub fn plan(seeds: &[Seed], now: DateTime<Utc>) -> Vec<String> {
    let since = (now - Duration::days(PUSHED_WITHIN_DAYS)).format("%Y-%m-%d");
    let mut queries: Vec<String> = Vec::new();
    for round in 0..2 {
        for s in seeds {
            let Some((first, second)) = pair(s, round) else {
                continue;
            };
            let mut q = format!("topic:{}", first.topic);
            if let Some(second) = second {
                q.push_str(" topic:");
                q.push_str(&second.topic);
            }
            // Broad subjects need the language to mean something.
            if first.weight + second.map_or(0, |t| t.weight) <= 2 * BROAD
                && let Some(language) = s.language.as_ref().filter(|l| !l.contains('"'))
            {
                let _ = write!(q, " language:\"{language}\"");
            }
            let _ = write!(q, " archived:false stars:>={MIN_STARS} pushed:>={since}");
            if !queries.contains(&q) {
                queries.push(q);
            }
        }
    }
    queries.truncate(MAX_QUERIES);
    queries
}

fn pair(s: &Seed, round: usize) -> Option<(&SeedTopic, Option<&SeedTopic>)> {
    let subjects: Vec<&SeedTopic> = s.topics.iter().filter(|t| !t.tech).collect();
    let techs: Vec<&SeedTopic> = s.topics.iter().filter(|t| t.tech).collect();
    let nth = |list: &[&'_ SeedTopic], i: usize| -> Option<usize> {
        (!list.is_empty()).then(|| i.min(list.len() - 1))
    };
    match (nth(&subjects, round), nth(&techs, round)) {
        (Some(a), Some(b)) => Some((subjects[a], Some(techs[b]))),
        // Only one kind: the first with the second, then with the third.
        (Some(_), None) => alone(&subjects, round),
        (None, Some(_)) => alone(&techs, round),
        (None, None) => None,
    }
}

fn alone<'a>(
    list: &[&'a SeedTopic],
    round: usize,
) -> Option<(&'a SeedTopic, Option<&'a SeedTopic>)> {
    let second = list.get(round + 1).copied();
    (round == 0 || second.is_some()).then(|| (list[0], second))
}

/// The project of yours that `repo` shares most with.
pub fn similar(repo: &Repo, seeds: &[Seed]) -> Option<Similar> {
    let topics: BTreeSet<String> = repo.topics.iter().map(|t| key(t)).collect();
    seeds
        .iter()
        .filter_map(|s| {
            let shared: Vec<&SeedTopic> = s
                .topics
                .iter()
                .filter(|t| topics.contains(&key(&t.topic)))
                .collect();
            if shared.is_empty() {
                return None;
            }
            let mut weight: i32 = shared.iter().map(|t| t.weight).sum();
            let mut names: Vec<String> = shared.iter().map(|t| t.topic.clone()).collect();
            if let (Some(a), Some(b)) = (&s.language, &repo.language)
                && a.eq_ignore_ascii_case(b)
            {
                weight += SAME_LANGUAGE;
                if !names.iter().any(|n| n.eq_ignore_ascii_case(a)) {
                    names.push(a.clone());
                }
            }
            (weight >= MIN_SIMILARITY).then(|| Similar {
                project: s.project.clone(),
                shared: names,
                weight,
            })
        })
        // The first (most recently pushed) wins a tie.
        .rev()
        .max_by_key(|s| s.weight)
}

/// What the picks are built from.
#[derive(Debug, Clone, Copy)]
pub struct Inputs<'a> {
    /// Your GitHub login: your own repositories are never picked.
    pub account: &'a str,
    pub trends: &'a [Trend],
    pub found: &'a [Found],
    /// Projects you star, follow or ignore.
    pub known: &'a [OssRepo],
    pub projects: &'a [Project],
    pub profile: &'a MatchProfile,
    pub interests: &'a [Interest],
    pub now: DateTime<Utc>,
}

/// Every project Explore knows, scored. Ignored ones are left out.
pub fn picks(i: &Inputs<'_>) -> Vec<Pick> {
    let own = format!("{}/", i.account.to_lowercase());
    let mut by_name: BTreeMap<String, Pick> = BTreeMap::new();
    let fresh = i
        .found
        .iter()
        .filter(|f| i.now - f.seen_at <= Duration::days(FOUND_DAYS));
    // Searches first: they know topics and dates, Trending does not.
    for f in fresh {
        let pick = by_name.entry(f.repo.full_name.to_lowercase()).or_default();
        pick.repo.repo = f.repo.clone();
    }
    for t in i.trends {
        let pick = by_name.entry(t.repo.full_name.to_lowercase()).or_default();
        if pick.repo.repo.full_name.is_empty() {
            pick.repo.repo = t.repo.clone();
        }
        let slot = match t.period {
            Period::Week => &mut pick.week,
            Period::Month => &mut pick.month,
        };
        *slot = (*slot).max(Some(t.gained));
    }
    for k in i.known {
        if let Some(pick) = by_name.get_mut(&k.repo.full_name.to_lowercase()) {
            pick.repo = k.clone();
        }
    }
    let seeds = seeds(i.projects, i.now);
    let tastes = tastes(i.known, i.profile);
    by_name
        .into_iter()
        .filter(|(name, p)| !name.starts_with(&own) && !p.repo.ignored() && !p.repo.repo.archived)
        .map(|(_, mut p)| {
            p.similar = similar(&p.repo.repo, &seeds);
            p.score = score(&p, i.profile, i.interests, &tastes);
            p
        })
        .collect()
}

fn add(m: &mut Match, points: i32, text: String) {
    m.points += points;
    m.factors.push(Factor { points, text });
}

/// Topics that repeat in the projects you star or follow, and that your own
/// technologies do not already count.
fn tastes(known: &[OssRepo], profile: &MatchProfile) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for r in known.iter().filter(|r| r.starred || r.following()) {
        let topics: BTreeSet<String> = r.repo.topics.iter().map(|t| t.to_lowercase()).collect();
        for t in topics {
            let counted = GENERIC_TOPICS.contains(&t.as_str())
                || tech::lookup(&t).is_some_and(|t| t.kind == TechKind::Language)
                || profile.tech_for(&t).is_some();
            if !counted {
                *counts.entry(t).or_default() += 1;
            }
        }
    }
    counts.retain(|_, n| *n >= TASTE_IN);
    counts
}

/// Topics of the project that repeat in what you star, the most frequent
/// first.
fn taste_factor(repo: &Repo, tastes: &HashMap<String, usize>, m: &mut Match) {
    let mut liked: Vec<(usize, String)> = repo
        .topics
        .iter()
        .map(|t| t.to_lowercase())
        .filter_map(|t| Some((*tastes.get(&t)?, t)))
        .collect();
    liked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let shown = usize::try_from(points::STARRED_TOPICS_MAX / points::STARRED_TOPIC).unwrap_or(0);
    let names: Vec<String> = liked.into_iter().take(shown).map(|(_, t)| t).collect();
    if let Ok(n @ 1..) = i32::try_from(names.len()) {
        add(
            m,
            points::STARRED_TOPIC * n,
            format!("topics you star often: {}", names.join(", ")),
        );
    }
}

fn score(
    p: &Pick,
    profile: &MatchProfile,
    interests: &[Interest],
    tastes: &HashMap<String, usize>,
) -> Match {
    let repo = &p.repo.repo;
    let mut m = Match::default();
    let mut techs = BTreeSet::new();
    if let Some(s) = &p.similar {
        add(
            &mut m,
            s.weight.min(points::SIMILAR_MAX),
            format!("like your {}: {}", s.project, s.shared.join(", ")),
        );
    }
    if let Some(lang) = &repo.language
        && let Some((rank, permille)) = profile.language(lang)
    {
        let pts = if rank < 3 {
            shared::LANGUAGE_TOP
        } else {
            shared::LANGUAGE
        };
        let share = format!("{}.{}%", permille / 10, permille % 10);
        add(
            &mut m,
            pts,
            format!("written in {lang}: {share} of your code"),
        );
        techs.insert(lang.clone());
    }
    let named = tech::from_description(repo.description.as_deref().unwrap_or(""));
    let words = repo
        .topics
        .iter()
        .map(String::as_str)
        .chain(named.iter().map(|d| d.id.as_str()));
    let mut left = shared::TECH_MAX;
    for word in words {
        let Some(t) = profile.tech_for(word) else {
            continue;
        };
        if left <= 0 || !techs.insert(t.name.clone()) {
            continue;
        }
        let pts = if t.recurrent {
            shared::TECH_RECURRENT
        } else if t.emerging {
            shared::TECH_EMERGING
        } else {
            shared::TECH
        }
        .min(left);
        left -= pts;
        let n = t.repos;
        let noun = if n == 1 { "repository" } else { "repositories" };
        add(
            &mut m,
            pts,
            format!("uses {}, in {n} {noun} of yours", t.name),
        );
    }
    interest_factors(repo, interests, &mut m);
    taste_factor(repo, tastes, &mut m);
    // Popularity alone is not a reason to show it "for you".
    m.tech_match = !m.factors.is_empty();
    if repo.stars >= points::ESTABLISHED_STARS {
        add(
            &mut m,
            points::ESTABLISHED,
            format!("established: {} stars", repo.stars),
        );
    }
    if let Some(gained) = p.week {
        add(
            &mut m,
            points::TREND_WEEK,
            format!("trending: +{gained} stars this week"),
        );
    } else if let Some(gained) = p.month {
        add(
            &mut m,
            points::TREND_MONTH,
            format!("trending: +{gained} stars this month"),
        );
    }
    m.techs = techs.into_iter().collect();
    m
}

/// Your interests whose keywords the project names.
fn interest_factors(repo: &Repo, interests: &[Interest], m: &mut Match) {
    let text = format!(
        "{} {} {}",
        repo.name,
        repo.description.as_deref().unwrap_or(""),
        repo.topics.join(" ")
    )
    .to_lowercase();
    let mut left = points::INTEREST_MAX;
    for interest in interests {
        let word = interest
            .keywords
            .iter()
            .map(|k| k.to_lowercase())
            .find(|k| !tech::AMBIGUOUS_TERMS.contains(&k.as_str()) && contains_term(&text, k));
        if let Some(word) = word
            && left > 0
        {
            left -= points::INTEREST;
            add(
                m,
                points::INTEREST,
                format!("your interest {}: {word}", interest.name),
            );
        }
    }
}

/// The lists of Explore.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum List {
    #[default]
    ForYou,
    Week,
    Month,
    Similar,
}

impl List {
    pub const ALL: [Self; 4] = [Self::ForYou, Self::Week, Self::Month, Self::Similar];

    pub const fn label(self) -> &'static str {
        match self {
            Self::ForYou => "For you",
            Self::Week => "This week",
            Self::Month => "This month",
            Self::Similar => "Like yours",
        }
    }

    /// How the list is ordered, in words.
    pub const fn order(self) -> &'static str {
        match self {
            Self::ForYou => "best match first",
            Self::Week => "most stars gained this week",
            Self::Month => "most stars gained this month",
            Self::Similar => "the closest to each of your repositories first",
        }
    }

    #[must_use]
    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|l| *l == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// The projects of a list, in its order. "For you" and "Like yours" leave
/// out what you already starred.
pub fn list(picks: &[Pick], list: List) -> Vec<&Pick> {
    let stars = |p: &Pick| Reverse(p.repo.repo.stars);
    let mut out: Vec<&Pick> = picks.iter().collect();
    match list {
        List::Week | List::Month => {
            let period = if list == List::Week {
                Period::Week
            } else {
                Period::Month
            };
            out.retain(|p| p.gained(period).is_some());
            out.sort_by_key(|p| (Reverse(p.gained(period)), stars(p)));
        }
        List::Similar => {
            out.retain(|p| p.similar.is_some() && !p.repo.starred);
            out.sort_by_key(|p| (Reverse(p.similar.as_ref().map(|s| s.weight)), stars(p)));
            // The closest to each of your repositories, then the next ones.
            let mut place: HashMap<&str, usize> = HashMap::new();
            let mut ranked: Vec<(usize, &Pick)> = out
                .into_iter()
                .map(|p| {
                    let project = p.similar.as_ref().map_or("", |s| s.project.as_str());
                    let n = place.entry(project).or_default();
                    *n += 1;
                    (*n, p)
                })
                .collect();
            ranked.sort_by_key(|(n, _)| *n);
            out = ranked.into_iter().map(|(_, p)| p).collect();
        }
        List::ForYou => {
            out.retain(|p| p.score.tech_match && !p.repo.starred);
            out.sort_by_key(|p| (Reverse(p.score.points), Reverse(p.week), stars(p)));
            // One repository of yours does not fill the list.
            let mut per_project: HashMap<&str, usize> = HashMap::new();
            out.retain(|p| {
                p.similar.as_ref().is_none_or(|s| {
                    let n = per_project.entry(&s.project).or_default();
                    *n += 1;
                    *n <= FOR_YOU_PER_PROJECT
                })
            });
            out.truncate(FOR_YOU);
        }
    }
    out
}

/// "+300 this week · +1200 this month", or nothing.
pub fn gains(p: &Pick) -> String {
    Period::ALL
        .iter()
        .filter_map(|period| Some(format!("+{} {}", p.gained(*period)?, period.label())))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::tech::Detection;
    use crate::github::{Analysis, StackProfile, Track, Tracking};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-27T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn repo(name: &str, language: &str, topics: &[&str], stars: u64) -> Repo {
        Repo {
            id: 1,
            name: name.rsplit('/').next().unwrap().into(),
            full_name: name.into(),
            language: Some(language.into()),
            topics: topics.iter().map(|t| (*t).to_owned()).collect(),
            stars,
            pushed_at: Some(now() - Duration::days(3)),
            ..Repo::default()
        }
    }

    fn project(name: &str, language: &str, topics: &[&str], techs: &[&str]) -> Project {
        Project {
            repo: repo(&format!("me/{name}"), language, topics, 1),
            analysis: Some(Analysis {
                languages: vec![(language.into(), 1000)],
                technologies: techs
                    .iter()
                    .map(|id| {
                        let t = tech::lookup(id).unwrap();
                        Detection {
                            id: t.id.into(),
                            name: t.name.into(),
                            kind: t.kind,
                            confidence: Confidence::Detected,
                            evidence: vec![],
                        }
                    })
                    .collect(),
                ..Analysis::default()
            }),
            ..Project::default()
        }
    }

    fn mine() -> Vec<Project> {
        vec![
            project(
                "radar",
                "Rust",
                &["cli", "open-source", "ratatui", "rust", "sqlite", "tui"],
                &["ratatui", "clap", "sqlite"],
            ),
            project("shop", "TypeScript", &[], &["hono", "drizzle", "vite"]),
        ]
    }

    fn trend(name: &str, language: &str, period: Period, gained: u64) -> Trend {
        Trend {
            repo: Repo {
                id: 0,
                ..repo(name, language, &[], 5000)
            },
            period,
            gained,
        }
    }

    fn found(repo: Repo) -> Found {
        Found {
            repo,
            seen_at: now(),
        }
    }

    fn build(trends: &[Trend], found: &[Found], known: &[OssRepo]) -> Vec<Pick> {
        let projects = mine();
        let profile = MatchProfile::build(&StackProfile::build(&projects, now()), &projects);
        picks(&Inputs {
            account: "me",
            trends,
            found,
            known,
            projects: &projects,
            profile: &profile,
            interests: &[],
            now: now(),
        })
    }

    fn names(list: &[&Pick]) -> Vec<String> {
        list.iter().map(|p| p.repo.repo.full_name.clone()).collect()
    }

    #[test]
    fn searches_combine_a_subject_with_a_framework() {
        let queries = plan(&seeds(&mine(), now()), now());
        assert!(
            queries[0].starts_with("topic:tui topic:ratatui archived:false stars:>=10"),
            "{queries:?}"
        );
        assert!(
            queries[1].starts_with("topic:drizzle-orm topic:hono "),
            "without topics the detected frameworks are used: {queries:?}"
        );
        assert!(queries.iter().all(|q| !q.contains("open-source")));
        assert!(queries.iter().all(|q| q.len() <= 256));
        assert!(queries.len() <= MAX_QUERIES);
    }

    #[test]
    fn broad_topics_are_searched_with_the_language() {
        let seeds = seeds(
            &[project("fetch", "Rust", &["cli", "terminal"], &[])],
            now(),
        );
        assert!(
            plan(&seeds, now())[0].starts_with("topic:cli topic:terminal language:\"Rust\" "),
            "{:?}",
            plan(&seeds, now())
        );
    }

    #[test]
    fn private_archived_and_old_repositories_are_never_searched() {
        let mut projects = mine();
        projects[0].repo.private = true;
        projects[1].repo.pushed_at = Some(now() - Duration::days(SEED_DAYS + 1));
        assert_eq!(seeds(&projects, now()), Vec::<Seed>::new());
    }

    #[test]
    fn similar_names_your_project_and_what_they_share() {
        let seeds = seeds(&mine(), now());
        let s = similar(&repo("a/sqltui", "Rust", &["tui", "sqlite"], 9), &seeds).unwrap();
        assert_eq!(s.project, "radar");
        assert_eq!(s.shared, ["tui", "sqlite", "Rust"]);
        assert!(similar(&repo("a/b", "Go", &["cli"], 9), &seeds).is_none());
        assert!(similar(&repo("a/b", "Rust", &["game"], 9), &seeds).is_none());
        let s = similar(&repo("a/b", "TypeScript", &["drizzle", "hono"], 9), &seeds).unwrap();
        assert_eq!(s.project, "shop", "aliases are the same technology");
    }

    #[test]
    fn trending_lists_order_by_stars_gained() {
        let trends = [
            trend("a/small", "Go", Period::Week, 100),
            trend("a/big", "Go", Period::Week, 900),
            // Also in the page of its language.
            trend("a/small", "Go", Period::Week, 90),
            trend("a/monthly", "Go", Period::Month, 5000),
        ];
        let picks = build(&trends, &[], &[]);
        assert_eq!(names(&list(&picks, List::Week)), ["a/big", "a/small"]);
        assert_eq!(names(&list(&picks, List::Month)), ["a/monthly"]);
        assert!(
            list(&picks, List::ForYou).is_empty(),
            "popularity alone is not for you"
        );
    }

    #[test]
    fn for_you_explains_every_point_and_skips_known_and_own_projects() {
        let trends = [
            trend("a/tool", "Rust", Period::Week, 300),
            trend("me/radar", "Rust", Period::Week, 999),
            trend("a/ignored", "Rust", Period::Week, 500),
        ];
        let known = [
            OssRepo {
                repo: repo("a/ignored", "Rust", &[], 1),
                tracking: Tracking {
                    track: Some(Track::Ignored),
                    ..Tracking::default()
                },
                ..OssRepo::default()
            },
            OssRepo {
                repo: repo("a/starred", "Rust", &["tui", "ratatui"], 1),
                starred: true,
                ..OssRepo::default()
            },
        ];
        let results = [
            found(repo("a/starred", "Rust", &["tui", "ratatui"], 1)),
            found(repo("a/monitor", "Rust", &["tui", "ratatui"], 50)),
            Found {
                seen_at: now() - Duration::days(FOUND_DAYS + 1),
                ..found(repo("a/stale", "Rust", &["tui", "ratatui"], 50))
            },
        ];
        let picks = build(&trends, &results, &known);
        let list = list(&picks, List::ForYou);
        assert_eq!(names(&list), ["a/monitor", "a/tool"]);
        for p in &list {
            let sum: i32 = p.score.factors.iter().map(|f| f.points).sum();
            assert_eq!(sum, p.score.points);
        }
        assert!(
            list[0].score.factors[0].text.contains("like your radar"),
            "{:?}",
            list[0].score
        );
        assert!(
            list[1]
                .score
                .factors
                .iter()
                .any(|f| f.text.contains("+300 stars this week"))
        );
    }

    #[test]
    fn similar_projects_take_turns_between_your_repositories() {
        let results = [
            found(repo("a/one", "Rust", &["tui", "ratatui", "sqlite"], 5)),
            found(repo("a/two", "Rust", &["tui", "ratatui"], 5)),
            found(repo("a/web", "TypeScript", &["hono", "drizzle"], 5)),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, mut f)| {
            f.repo.id = i64::try_from(i).unwrap() + 1;
            f
        })
        .collect::<Vec<_>>();
        let picks = build(&[], &results, &[]);
        assert_eq!(
            names(&list(&picks, List::Similar)),
            ["a/one", "a/web", "a/two"]
        );
    }

    #[test]
    fn topics_you_star_often_count_as_taste() {
        let starred = |i: i64| OssRepo {
            repo: Repo {
                id: i,
                ..repo(&format!("s/{i}"), "Go", &["wayland", "go", "awesome"], 1)
            },
            starred: true,
            ..OssRepo::default()
        };
        let results = [found(repo("a/bar", "C", &["wayland", "awesome"], 5))];
        let known: Vec<OssRepo> = (10..13).map(starred).collect();
        let picks = build(&[], &results, &known);
        assert_eq!(picks[0].score.points, points::STARRED_TOPIC);
        assert_eq!(
            picks[0].score.factors[0].text,
            "topics you star often: wayland"
        );
        let picks = build(&[], &results, &known[..2]);
        assert!(!picks[0].score.tech_match, "twice is not often");
    }

    #[test]
    fn interests_match_whole_words_of_the_description() {
        let interest = Interest {
            name: "Linux".into(),
            keywords: vec!["go".into(), "linux".into()],
            ..Interest::default()
        };
        let mut pick = Pick::default();
        pick.repo.repo.description = Some("Ready to go".into());
        let profile = MatchProfile::default();
        assert!(
            !score(
                &pick,
                &profile,
                std::slice::from_ref(&interest),
                &HashMap::new()
            )
            .tech_match
        );
        pick.repo.repo.description = Some("A Linux launcher".into());
        let m = score(&pick, &profile, &[interest], &HashMap::new());
        assert_eq!(m.points, points::INTEREST);
        assert_eq!(m.factors[0].text, "your interest Linux: linux");
    }
}
