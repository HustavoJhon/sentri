//! What your projects say about your stack, ready to match opportunities.
//!
//! Built from data already stored (My Projects), with fixed rules, and
//! never presented as skill or experience: a tier says how many of your
//! repositories show a technology, not how well you know it.
//!
//! | Tier | Rule |
//! |---|---|
//! | predominant | a language with at least 25 % of your code, or a technology detected in 3+ repositories that are at least 40 % of those analyzed |
//! | recurrent | detected in 2+ repositories (a language: in 2+ repositories) |
//! | in one project | detected in a single repository |
//! | mentioned | only an indirect signal (a topic or the description) |
//! | topic | a topic (not a known technology) on 2+ of your repositories |
//!
//! Independently, a technology is **active** when one of its repositories
//! had a push in the last [`ACTIVE_DAYS`] days and is not archived.
//!
//! Forks, repositories no longer listed and anything you excluded are left
//! out.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::repo::Project;
use super::stack::StackProfile;
use super::tech::{self, TechKind};

pub const ACTIVE_DAYS: i64 = 30;
/// Thousandths of your code for a language to be predominant.
pub const PREDOMINANT_LANGUAGE_PERMILLE: u32 = 250;
pub const PREDOMINANT_MIN_REPOS: usize = 3;
/// Percent of the analyzed repositories for a technology to be predominant.
pub const PREDOMINANT_SHARE: usize = 40;
/// A language counts in a repository from this share of its code.
const LANGUAGE_MIN_PERMILLE: u64 = 10;
/// Repositories named per technology.
pub const MAX_PROJECTS: usize = 3;

/// Topics too generic to say anything about an opportunity.
const GENERIC_TOPICS: &[&str] = &[
    "api",
    "app",
    "apps",
    "cli",
    "web",
    "website",
    "tool",
    "tools",
    "library",
    "lib",
    "project",
    "projects",
    "portfolio",
    "demo",
    "example",
    "examples",
    "template",
    "learning",
    "school",
    "homework",
    "test",
    "testing",
    "hacktoberfest",
    "personal",
    "dotfiles",
    "config",
    "notes",
    "university",
    "course",
    "tutorial",
    "practice",
    "awesome",
    "open-source",
    "opensource",
];

/// How many of your repositories show a technology.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Predominant,
    Recurrent,
    Detected,
    Mentioned,
    Topic,
}

impl Tier {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Predominant => "predominant",
            Self::Recurrent => "recurrent",
            Self::Detected => "in one project",
            Self::Mentioned => "mentioned",
            Self::Topic => "topic",
        }
    }
}

/// One technology (or recurrent topic) of your profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileTech {
    /// Catalog id, or the lowercase name/topic.
    pub id: String,
    pub name: String,
    /// `None` for topics.
    pub kind: Option<TechKind>,
    pub tier: Tier,
    /// One of its repositories had a recent push.
    pub active: bool,
    /// Repositories that show it.
    pub repos: usize,
    /// Names of some of them, most recently pushed first.
    pub projects: Vec<String>,
    /// Lowercase words that name it in an opportunity text.
    pub terms: Vec<String>,
}

/// Your stack, as the feed matches it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TechProfile {
    /// Strongest tier first, then most repositories.
    pub techs: Vec<ProfileTech>,
    /// Repositories that counted.
    pub repos: usize,
    pub built_at: Option<DateTime<Utc>>,
}

/// What you left out of the analysis.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Exclusions {
    /// Lowercase `owner/name`.
    pub repos: BTreeSet<String>,
    /// Lowercase technology ids (or language names).
    pub techs: BTreeSet<String>,
}

/// The id a technology or language name is known by.
pub fn tech_key(name: &str) -> String {
    tech::lookup(name).map_or_else(|| name.trim().to_lowercase(), |t| t.id.to_owned())
}

impl Exclusions {
    pub fn is_empty(&self) -> bool {
        self.repos.is_empty() && self.techs.is_empty()
    }

    pub fn excludes_repo(&self, full_name: &str) -> bool {
        self.repos.contains(&full_name.to_lowercase())
    }

    pub fn excludes_tech(&self, name: &str) -> bool {
        self.techs.contains(&tech_key(name))
    }

    /// The projects without the excluded repositories, and without the
    /// excluded technologies in their analysis.
    pub fn projects(&self, projects: Vec<Project>) -> Vec<Project> {
        if self.is_empty() {
            return projects;
        }
        projects
            .into_iter()
            .filter(|p| !self.excludes_repo(&p.repo.full_name))
            .map(|mut p| {
                if let Some(a) = &mut p.analysis {
                    a.technologies.retain(|d| !self.excludes_tech(&d.id));
                    a.languages.retain(|(l, _)| !self.excludes_tech(l));
                }
                if p.repo
                    .language
                    .as_deref()
                    .is_some_and(|l| self.excludes_tech(l))
                {
                    p.repo.language = None;
                }
                p
            })
            .collect()
    }

    /// The profile without the excluded technologies (including those only
    /// a description or topic suggested).
    pub fn stack(&self, mut stack: StackProfile) -> StackProfile {
        if self.techs.is_empty() {
            return stack;
        }
        stack.technologies.retain(|t| !self.excludes_tech(&t.id));
        stack.languages.retain(|l| !self.excludes_tech(&l.name));
        for list in [&mut stack.recurrent, &mut stack.emerging, &mut stack.fading] {
            list.retain(|id| !self.excludes_tech(id));
        }
        stack
    }
}

/// Short name of a repository (`owner/name` → `name`).
fn short(full_name: &str) -> String {
    full_name.rsplit('/').next().unwrap_or(full_name).to_owned()
}

impl TechProfile {
    /// Names to search jobs with: your strongest languages, runtimes,
    /// frameworks and libraries. Markup, styles, tools and technologies seen
    /// in a single project say little about the work you look for.
    pub fn job_terms(&self, limit: usize) -> Vec<String> {
        self.techs
            .iter()
            .filter(|t| matches!(t.tier, Tier::Predominant | Tier::Recurrent))
            .filter(|t| {
                matches!(
                    t.kind,
                    Some(
                        TechKind::Language
                            | TechKind::Runtime
                            | TechKind::Framework
                            | TechKind::Library
                    )
                ) && !matches!(t.id.as_str(), "html" | "css" | "shell" | "tailwind")
            })
            .take(limit)
            .map(|t| t.name.clone())
            .collect()
    }

    /// The profile of your own repositories, minus what you excluded.
    pub fn build(projects: &[Project], exclusions: &Exclusions, now: DateTime<Utc>) -> Self {
        let projects = exclusions.projects(
            projects
                .iter()
                .filter(|p| !p.repo.fork && p.missing_since.is_none())
                .cloned()
                .collect(),
        );
        let stack = exclusions.stack(StackProfile::build(&projects, now));
        let mut ordered: Vec<&Project> = projects.iter().collect();
        ordered.sort_by_key(|p| std::cmp::Reverse(p.repo.last_push()));
        let active_since = now - Duration::days(ACTIVE_DAYS);
        let active: BTreeSet<&str> = ordered
            .iter()
            .filter(|p| !p.repo.archived && p.repo.last_push().is_some_and(|t| t >= active_since))
            .map(|p| p.repo.full_name.as_str())
            .collect();
        let mut techs = languages(&ordered, &stack, &active);
        techs.extend(technologies(&stack, &active, exclusions));
        techs.extend(topics(&ordered, &active, exclusions));
        techs.retain(|t| !t.terms.is_empty());
        techs.sort_by(|a, b| {
            (a.tier, std::cmp::Reverse(a.repos), a.name.to_lowercase()).cmp(&(
                b.tier,
                std::cmp::Reverse(b.repos),
                b.name.to_lowercase(),
            ))
        });
        Self {
            techs,
            repos: projects.len(),
            built_at: Some(now),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.techs.is_empty()
    }

    pub fn tech(&self, id: &str) -> Option<&ProfileTech> {
        self.techs.iter().find(|t| t.id == id)
    }
}

/// Languages per repository: GitHub's bytes (1 %+ of the repository) or,
/// without an analysis, its primary language.
fn languages(
    ordered: &[&Project],
    stack: &StackProfile,
    active: &BTreeSet<&str>,
) -> Vec<ProfileTech> {
    let mut by_id: BTreeMap<String, (String, Vec<&str>)> = BTreeMap::new();
    for p in ordered {
        let mut names: Vec<&str> = p.repo.language.as_deref().into_iter().collect();
        if let Some(a) = &p.analysis {
            let total: u64 = a.languages.iter().map(|(_, b)| b).sum();
            names.extend(
                a.languages
                    .iter()
                    .filter(|(_, b)| b * 1000 >= total.max(1) * LANGUAGE_MIN_PERMILLE)
                    .map(|(l, _)| l.as_str()),
            );
        }
        let mut seen = BTreeSet::new();
        for name in names {
            // Dockerfile, Makefile… are tools here, found by their files.
            if tech::lookup(name).is_some_and(|t| t.kind != TechKind::Language) {
                continue;
            }
            let id = tech_key(name);
            if seen.insert(id.clone()) {
                let entry = by_id
                    .entry(id)
                    .or_insert_with(|| (crate::text::clean(name, 40), Vec::new()));
                entry.1.push(p.repo.full_name.as_str());
            }
        }
    }
    by_id
        .into_iter()
        .filter(|(id, _)| stack.languages.iter().any(|l| tech_key(&l.name) == *id))
        .map(|(id, (name, repos))| {
            let permille = stack
                .languages
                .iter()
                .find(|l| tech_key(&l.name) == id)
                .map_or(0, |l| l.permille);
            let tier = if permille >= PREDOMINANT_LANGUAGE_PERMILLE {
                Tier::Predominant
            } else if repos.len() >= 2 {
                Tier::Recurrent
            } else {
                Tier::Detected
            };
            ProfileTech {
                terms: terms_for(&id, &name),
                kind: Some(TechKind::Language),
                tier,
                active: repos.iter().any(|r| active.contains(r)),
                repos: repos.len(),
                projects: repos.iter().take(MAX_PROJECTS).map(|r| short(r)).collect(),
                id,
                name,
            }
        })
        .collect()
}

fn technologies(
    stack: &StackProfile,
    active: &BTreeSet<&str>,
    exclusions: &Exclusions,
) -> Vec<ProfileTech> {
    stack
        .technologies
        .iter()
        .filter(|t| !exclusions.excludes_tech(&t.id))
        .map(|t| {
            let detected = t.detected_in.len();
            let tier = if detected >= PREDOMINANT_MIN_REPOS
                && detected * 100 >= stack.analyzed * PREDOMINANT_SHARE
            {
                Tier::Predominant
            } else if detected >= 2 {
                Tier::Recurrent
            } else if detected == 1 {
                Tier::Detected
            } else {
                Tier::Mentioned
            };
            let repos = if detected > 0 {
                &t.detected_in
            } else {
                &t.inferred_in
            };
            ProfileTech {
                id: t.id.clone(),
                name: t.name.clone(),
                kind: Some(t.kind),
                tier,
                active: repos.iter().any(|r| active.contains(r.as_str())),
                repos: repos.len(),
                projects: repos.iter().take(MAX_PROJECTS).map(|r| short(r)).collect(),
                terms: terms_for(&t.id, &t.name),
            }
        })
        .collect()
}

/// Topics on 2+ repositories that are not a known technology (those are
/// already counted) nor too generic.
fn topics(
    ordered: &[&Project],
    active: &BTreeSet<&str>,
    exclusions: &Exclusions,
) -> Vec<ProfileTech> {
    let mut by_topic: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for p in ordered {
        for topic in &p.repo.topics {
            let topic = crate::text::clean(topic, 40).to_lowercase();
            let usable = topic.len() >= 3
                && topic.chars().all(|c| c.is_alphanumeric() || c == '-')
                && tech::lookup(&topic).is_none()
                && !GENERIC_TOPICS.contains(&topic.as_str())
                && !exclusions.excludes_tech(&topic);
            if usable {
                let repos = by_topic.entry(topic).or_default();
                if !repos.contains(&p.repo.full_name.as_str()) {
                    repos.push(p.repo.full_name.as_str());
                }
            }
        }
    }
    by_topic
        .into_iter()
        .filter(|(_, repos)| repos.len() >= 2)
        .map(|(topic, repos)| {
            let mut terms = vec![topic.clone()];
            if topic.contains('-') {
                terms.push(topic.replace('-', " "));
            }
            ProfileTech {
                name: topic.clone(),
                id: topic,
                kind: None,
                tier: Tier::Topic,
                active: repos.iter().any(|r| active.contains(r)),
                repos: repos.len(),
                projects: repos.iter().take(MAX_PROJECTS).map(|r| short(r)).collect(),
                terms,
            }
        })
        .collect()
}

/// Safe words for a technology: the catalog's, or its own name when the
/// catalog does not know it.
fn terms_for(id: &str, name: &str) -> Vec<String> {
    tech::lookup(id).map_or_else(
        || {
            let lower = name.to_lowercase();
            if lower.len() > 1 && !tech::AMBIGUOUS_TERMS.contains(&lower.as_str()) {
                vec![lower]
            } else {
                Vec::new()
            }
        },
        tech::text_terms,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::repo::{Analysis, Repo};
    use crate::github::tech::{Confidence, Detection, Evidence};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-14T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn detection(id: &str, name: &str, kind: TechKind) -> Detection {
        Detection {
            id: id.into(),
            name: name.into(),
            kind,
            confidence: Confidence::Detected,
            evidence: vec![Evidence::File { path: "x".into() }],
        }
    }

    fn project(name: &str, days_ago: i64, langs: &[(&str, u64)], techs: &[Detection]) -> Project {
        Project {
            repo: Repo {
                id: i64::from(u32::try_from(name.len()).unwrap()) * 1000 + days_ago,
                full_name: format!("me/{name}"),
                name: name.into(),
                html_url: format!("https://github.com/me/{name}"),
                language: langs.first().map(|(l, _)| (*l).to_owned()),
                topics: vec!["distributed-systems".into(), "cli".into()],
                created_at: Some(now() - Duration::days(900)),
                pushed_at: Some(now() - Duration::days(days_ago)),
                ..Repo::default()
            },
            analysis: Some(Analysis {
                analyzed_at: Some(now()),
                languages: langs.iter().map(|(l, b)| ((*l).to_owned(), *b)).collect(),
                technologies: techs.to_vec(),
                ..Analysis::default()
            }),
            ..Project::default()
        }
    }

    fn sample() -> Vec<Project> {
        let pg = detection("postgresql", "PostgreSQL", TechKind::Database);
        let docker = detection("docker", "Docker", TechKind::Infrastructure);
        vec![
            project(
                "sentri",
                3,
                &[("Rust", 9000), ("Shell", 50)],
                &[pg.clone(), docker.clone()],
            ),
            project("api", 60, &[("Rust", 5000)], &[pg, docker.clone()]),
            project("site", 400, &[("TypeScript", 3000)], &[docker]),
        ]
    }

    #[test]
    fn tiers_follow_fixed_rules() {
        let profile = TechProfile::build(&sample(), &Exclusions::default(), now());
        let tier = |id: &str| profile.tech(id).map(|t| t.tier);
        assert_eq!(tier("rust"), Some(Tier::Predominant), "82 % of the code");
        assert_eq!(tier("typescript"), Some(Tier::Detected), "17 %, one repo");
        assert_eq!(tier("docker"), Some(Tier::Predominant), "3 of 3 analyzed");
        assert_eq!(tier("postgresql"), Some(Tier::Recurrent));
        assert_eq!(tier("distributed-systems"), Some(Tier::Topic));
        assert_eq!(tier("cli"), None, "too generic");
        assert_eq!(tier("shell"), None, "under 1 % of its repository");
        let rust = profile.tech("rust").unwrap();
        assert!(rust.active, "sentri was pushed 3 days ago");
        assert_eq!(rust.projects, ["sentri", "api"], "most recent first");
        assert!(!profile.tech("typescript").unwrap().active);
        assert_eq!(profile.techs[0].tier, Tier::Predominant);
        assert!(
            profile
                .tech("distributed-systems")
                .unwrap()
                .terms
                .contains(&"distributed systems".to_owned())
        );
    }

    #[test]
    fn exclusions_remove_repositories_and_technologies() {
        let exclusions = Exclusions {
            repos: BTreeSet::from(["me/sentri".to_owned()]),
            techs: BTreeSet::from(["docker".to_owned()]),
        };
        let profile = TechProfile::build(&sample(), &exclusions, now());
        assert_eq!(profile.repos, 2);
        assert!(profile.tech("docker").is_none());
        let pg = profile.tech("postgresql").unwrap();
        assert_eq!((pg.tier, pg.repos), (Tier::Detected, 1), "only api is left");
        assert!(!profile.tech("rust").unwrap().active, "api: 60 days");
        assert!(exclusions.excludes_tech("Docker"));
        assert!(exclusions.excludes_repo("Me/Sentri"));
    }

    #[test]
    fn forks_and_unlisted_repositories_do_not_count() {
        let mut projects = sample();
        projects[0].repo.fork = true;
        projects[1].missing_since = Some(now());
        let profile = TechProfile::build(&projects, &Exclusions::default(), now());
        assert_eq!(profile.repos, 1);
        assert!(profile.tech("rust").is_none());
    }
}
