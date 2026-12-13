//! The technology profile: what your own repositories use, counted in
//! repositories (never presented as years or levels of experience).
//!
//! Only your own work counts: forks are left out. Every list has a rule:
//!
//! - **recurrent**: detected (direct evidence) in at least
//!   [`RECURRENT_MIN_REPOS`] repositories;
//! - **emerging**: every repository where it is detected was created in the
//!   last [`EMERGING_DAYS`] days, and you have older repositories (on a new
//!   account everything would be "new");
//! - **fading**: detected only in repositories without a push for
//!   [`FADING_DAYS`] days, while other repositories had pushes since.
//!
//! Language shares are bytes of code as GitHub's languages API counts them,
//! summed over the analyzed repositories.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};

use super::repo::Project;
use super::tech::{Confidence, TechKind};

pub const RECURRENT_MIN_REPOS: usize = 2;
pub const EMERGING_DAYS: i64 = 180;
pub const FADING_DAYS: i64 = 365;

/// One technology across repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechUse {
    pub id: String,
    pub name: String,
    pub kind: TechKind,
    /// Repositories with direct evidence, most recently pushed first.
    pub detected_in: Vec<String>,
    /// Repositories with only an indirect signal.
    pub inferred_in: Vec<String>,
    /// Creation date of the oldest repository where it is detected.
    pub first_seen: Option<DateTime<Utc>>,
    /// Latest push among repositories where it is detected.
    pub last_push: Option<DateTime<Utc>>,
}

/// One language across repositories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LanguageShare {
    pub name: String,
    pub bytes: u64,
    /// Thousandths of all analyzed bytes.
    pub permille: u32,
    /// Repositories where GitHub reports it as the primary language.
    pub primary_in: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StackProfile {
    /// Own repositories (forks excluded).
    pub repos: usize,
    /// Of those, how many have an analysis.
    pub analyzed: usize,
    /// Largest share first.
    pub languages: Vec<LanguageShare>,
    /// Non-language technologies, most repositories first.
    pub technologies: Vec<TechUse>,
    /// Ids, in the order of `technologies`.
    pub recurrent: Vec<String>,
    pub emerging: Vec<String>,
    pub fading: Vec<String>,
}

impl StackProfile {
    pub fn build(projects: &[Project], now: DateTime<Utc>) -> Self {
        let own: Vec<&Project> = projects.iter().filter(|p| !p.repo.fork).collect();
        let mut profile = Self {
            repos: own.len(),
            analyzed: own.iter().filter(|p| p.analysis.is_some()).count(),
            ..Self::default()
        };
        profile.languages = languages(&own);
        profile.technologies = technologies(&own);
        let emerging_since = now - Duration::days(EMERGING_DAYS);
        let fading_since = now - Duration::days(FADING_DAYS);
        let has_older = own
            .iter()
            .any(|p| p.repo.created_at.is_some_and(|c| c < emerging_since));
        let recent_push = own
            .iter()
            .any(|p| p.repo.last_push().is_some_and(|t| t >= fading_since));
        for t in &profile.technologies {
            if t.detected_in.len() >= RECURRENT_MIN_REPOS {
                profile.recurrent.push(t.id.clone());
            }
            if t.detected_in.is_empty() {
                continue;
            }
            if has_older && t.first_seen.is_some_and(|f| f >= emerging_since) {
                profile.emerging.push(t.id.clone());
            }
            if recent_push && t.last_push.is_none_or(|l| l < fading_since) {
                profile.fading.push(t.id.clone());
            }
        }
        profile
    }

    pub fn tech(&self, id: &str) -> Option<&TechUse> {
        self.technologies.iter().find(|t| t.id == id)
    }

    /// Technologies of one kind group (see [`TechKind::group`]).
    pub fn group(&self, group: &str) -> Vec<&TechUse> {
        self.technologies
            .iter()
            .filter(|t| t.kind.group() == group)
            .collect()
    }
}

fn languages(own: &[&Project]) -> Vec<LanguageShare> {
    let mut bytes: BTreeMap<String, u64> = BTreeMap::new();
    let mut primary: BTreeMap<String, usize> = BTreeMap::new();
    for p in own {
        if let Some(lang) = &p.repo.language {
            *primary.entry(lang.clone()).or_default() += 1;
        }
        for (lang, n) in p.analysis.iter().flat_map(|a| &a.languages) {
            *bytes.entry(lang.clone()).or_default() += n;
        }
    }
    let total: u64 = bytes.values().sum();
    let mut names: Vec<String> = bytes.keys().chain(primary.keys()).cloned().collect();
    names.sort();
    names.dedup();
    let mut out: Vec<LanguageShare> = names
        .into_iter()
        .map(|name| {
            let b = bytes.get(&name).copied().unwrap_or(0);
            LanguageShare {
                permille: b
                    .saturating_mul(1000)
                    .checked_div(total)
                    .map_or(0, |v| u32::try_from(v).unwrap_or(1000)),
                bytes: b,
                primary_in: primary.get(&name).copied().unwrap_or(0),
                name,
            }
        })
        .collect();
    out.sort_by(|a, b| (b.bytes, b.primary_in, &a.name).cmp(&(a.bytes, a.primary_in, &b.name)));
    out
}

fn technologies(own: &[&Project]) -> Vec<TechUse> {
    let mut by_id: BTreeMap<String, TechUse> = BTreeMap::new();
    // Most recently pushed first, so repository lists read newest first.
    let mut ordered: Vec<&&Project> = own.iter().collect();
    ordered.sort_by_key(|p| std::cmp::Reverse(p.repo.last_push()));
    for p in ordered {
        for d in p.technologies() {
            if d.kind == TechKind::Language {
                continue;
            }
            let entry = by_id.entry(d.id.clone()).or_insert_with(|| TechUse {
                id: d.id.clone(),
                name: d.name.clone(),
                kind: d.kind,
                detected_in: Vec::new(),
                inferred_in: Vec::new(),
                first_seen: None,
                last_push: None,
            });
            let repo = p.repo.full_name.clone();
            match d.confidence {
                Confidence::Detected => {
                    entry.detected_in.push(repo);
                    entry.first_seen = match (entry.first_seen, p.repo.created_at) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                    entry.last_push = entry.last_push.max(p.repo.last_push());
                }
                Confidence::Inferred => entry.inferred_in.push(repo),
            }
        }
    }
    let mut out: Vec<TechUse> = by_id.into_values().collect();
    out.sort_by(|a, b| {
        (
            b.detected_in.len(),
            b.inferred_in.len(),
            a.name.to_lowercase(),
        )
            .cmp(&(
                a.detected_in.len(),
                a.inferred_in.len(),
                b.name.to_lowercase(),
            ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::repo::{Analysis, Repo};
    use crate::github::tech::{Detection, Evidence};

    fn at(days_ago: i64) -> DateTime<Utc> {
        now() - Duration::days(days_ago)
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn det(id: &str, kind: TechKind, confidence: Confidence) -> Detection {
        Detection {
            id: id.into(),
            name: id.to_uppercase(),
            kind,
            confidence,
            evidence: vec![Evidence::File { path: "x".into() }],
        }
    }

    fn project(
        name: &str,
        created: i64,
        pushed: i64,
        lang: &str,
        langs: &[(&str, u64)],
        techs: Vec<Detection>,
    ) -> Project {
        Project {
            repo: Repo {
                full_name: format!("me/{name}"),
                name: name.into(),
                language: Some(lang.into()),
                created_at: Some(at(created)),
                pushed_at: Some(at(pushed)),
                ..Repo::default()
            },
            analysis: Some(Analysis {
                languages: langs.iter().map(|(l, b)| ((*l).into(), *b)).collect(),
                technologies: techs,
                ..Analysis::default()
            }),
            ..Project::default()
        }
    }

    #[test]
    fn recurrent_emerging_and_fading_follow_their_rules() {
        use Confidence::{Detected, Inferred};
        use TechKind::{Database, Framework, Infrastructure};
        let projects = vec![
            project(
                "api",
                900,
                3,
                "Rust",
                &[("Rust", 9000), ("Shell", 1000)],
                vec![
                    det("docker", Infrastructure, Detected),
                    det("postgresql", Database, Inferred),
                ],
            ),
            project(
                "tui",
                700,
                10,
                "Rust",
                &[("Rust", 5000)],
                vec![det("docker", Infrastructure, Detected)],
            ),
            project(
                "web",
                60,
                1,
                "TypeScript",
                &[("TypeScript", 5000)],
                vec![det("drizzle", Framework, Detected)],
            ),
            project(
                "old",
                1500,
                800,
                "PHP",
                &[("PHP", 1000)],
                vec![det("laravel", Framework, Detected)],
            ),
            Project {
                repo: Repo {
                    full_name: "me/fork".into(),
                    fork: true,
                    language: Some("C".into()),
                    ..Repo::default()
                },
                analysis: Some(Analysis {
                    technologies: vec![det("cmake", Infrastructure, Detected)],
                    ..Analysis::default()
                }),
                ..Project::default()
            },
        ];
        let p = StackProfile::build(&projects, now());
        assert_eq!(p.repos, 4, "forks excluded");
        assert_eq!(p.analyzed, 4);
        assert_eq!(p.recurrent, ["docker"]);
        assert_eq!(p.emerging, ["drizzle"]);
        assert_eq!(p.fading, ["laravel"]);
        assert!(p.tech("cmake").is_none(), "fork technologies do not count");
        let docker = p.tech("docker").unwrap();
        assert_eq!(
            docker.detected_in,
            ["me/api", "me/tui"],
            "newest push first"
        );
        let pg = p.tech("postgresql").unwrap();
        assert_eq!(pg.detected_in, Vec::<String>::new());
        assert_eq!(pg.inferred_in, ["me/api"]);
        assert!(!p.recurrent.contains(&"postgresql".to_owned()));

        let rust = &p.languages[0];
        assert_eq!(rust.name, "Rust");
        assert_eq!(rust.bytes, 14_000);
        assert_eq!(rust.permille, 666, "14000 of 21000 bytes");
        assert_eq!(rust.primary_in, 2);
        assert!(p.languages.iter().all(|l| l.name != "C"));
        assert_eq!(p.group("Databases").len(), 1);
    }

    #[test]
    fn a_new_account_has_no_emerging_technologies() {
        let projects = vec![project(
            "first",
            10,
            1,
            "Go",
            &[("Go", 10)],
            vec![det(
                "docker",
                TechKind::Infrastructure,
                Confidence::Detected,
            )],
        )];
        let p = StackProfile::build(&projects, now());
        assert_eq!(p.emerging, Vec::<String>::new());
        assert_eq!(p.fading, Vec::<String>::new());
        assert_eq!(
            p.recurrent,
            Vec::<String>::new(),
            "one repository is not recurrent"
        );
    }

    #[test]
    fn unanalyzed_repositories_still_count_primary_languages() {
        let projects = vec![Project {
            repo: Repo {
                full_name: "me/x".into(),
                language: Some("Go".into()),
                ..Repo::default()
            },
            ..Project::default()
        }];
        let p = StackProfile::build(&projects, now());
        assert_eq!(p.analyzed, 0);
        assert_eq!(p.languages[0].primary_in, 1);
        assert_eq!(p.languages[0].permille, 0);
    }
}
