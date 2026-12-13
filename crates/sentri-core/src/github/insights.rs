//! Recommendations from fixed rules over your repositories.
//!
//! Each one says what is recommended, why, the data behind it and what you
//! could do. Rules only fire on evidence (dates, counters, detections);
//! nothing is sent anywhere and no model is involved. Outdated dependencies
//! are not reported: verifying them needs package registries SENTRI does not
//! query.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use super::activity::{self, Activity};
use super::repo::Project;
use super::stack::StackProfile;
use super::tech::{Side, TechKind};
use crate::query::Kind;

/// At most this many recommendations in all, and per rule.
pub const MAX_TOTAL: usize = 12;
pub const MAX_PER_RULE: usize = 3;
/// A release older than this, with steady commits since, suggests another.
pub const RELEASE_AGE_DAYS: i64 = 90;
/// Commits in the last 12 weeks that count as steady work.
pub const RELEASE_MIN_COMMITS: u32 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Pull requests waiting in your repositories.
    PullRequests,
    /// Steady commits since the last release.
    Release,
    /// Local opportunities (courses, events, open source) match a
    /// technology you use repeatedly or started using.
    Learning,
    /// A technology recurs in your repositories but is not an interest.
    Recurrent,
    /// A technology appeared in your recent repositories.
    Emerging,
    /// Frontend and backend repositories that look like one product.
    Integration,
    /// A public repository others use has no license.
    License,
    /// No push for months, yet issues or stars.
    Review,
    /// Open Source: a starred project that fits your stack and is active.
    Follow,
    /// Open Source: labeled issues open for contributors in a project you
    /// star or follow.
    Contribute,
    /// Open Source: a project you follow published a release.
    Released,
    /// Open Source: a project you follow went quiet or was archived.
    Quiet,
    /// Open Source: a project found through issue search that fits your
    /// stack.
    Explore,
}

impl Rule {
    pub const fn label(self) -> &'static str {
        match self {
            Self::PullRequests => "pull requests",
            Self::Release => "release",
            Self::Learning => "learning",
            Self::Recurrent => "recurrent",
            Self::Emerging => "new technology",
            Self::Integration => "integration",
            Self::License => "license",
            Self::Review => "review",
            Self::Follow => "follow",
            Self::Contribute => "contribute",
            Self::Released => "new release",
            Self::Quiet => "gone quiet",
            Self::Explore => "explore",
        }
    }
}

/// A search SENTRI can run for the user (Phase 1 search syntax).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchLink {
    pub text: String,
    pub kinds: Vec<Kind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    pub rule: Rule,
    /// What is recommended.
    pub title: String,
    /// Why.
    pub why: String,
    /// The data behind it.
    pub evidence: Vec<String>,
    /// What the user could do.
    pub action: String,
    /// The repository it is about.
    pub repo: Option<String>,
    /// Enter runs this search.
    pub search: Option<SearchLink>,
    /// Your technologies it matches (coincidence, not experience).
    #[serde(default)]
    pub techs: Vec<String>,
    /// The activity observed, in words ("push 3 days ago · release 2 weeks ago").
    #[serde(default)]
    pub activity: Option<String>,
}

/// Opportunities stored locally that mention a technology.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalMatches {
    pub tech: String,
    pub learning: usize,
    pub collaboration: usize,
}

/// Kinds counted as learning resources.
pub const LEARNING_KINDS: [Kind; 2] = [Kind::Courses, Kind::Events];
/// Kinds counted as collaboration.
pub const COLLABORATION_KINDS: [Kind; 2] = [Kind::OpenSource, Kind::Hackathons];

/// What the rules need besides the repositories.
#[derive(Debug, Clone, Default)]
pub struct Context {
    pub now: DateTime<Utc>,
    /// Interest names and keywords, lowercase.
    pub interests: Vec<String>,
    /// From the local database, for recurrent and emerging technologies.
    pub local: Vec<LocalMatches>,
}

/// Technologies worth matching against local opportunities.
pub fn techs_to_match(stack: &StackProfile) -> Vec<(String, String)> {
    let mut ids: Vec<&String> = stack.recurrent.iter().take(5).collect();
    ids.extend(stack.emerging.iter().take(3));
    ids.dedup();
    ids.into_iter()
        .filter_map(|id| stack.tech(id))
        .map(|t| (t.id.clone(), t.name.clone()))
        .collect()
}

/// Every recommendation, most useful first.
pub fn recommend(projects: &[Project], stack: &StackProfile, ctx: &Context) -> Vec<Recommendation> {
    let own: Vec<&Project> = projects
        .iter()
        .filter(|p| !p.repo.fork && p.missing_since.is_none())
        .collect();
    let mut out = Vec::new();
    out.extend(pull_requests(&own));
    out.extend(releases(&own, ctx.now));
    out.extend(learning(stack, ctx));
    out.extend(recurrent(stack, ctx));
    out.extend(emerging(stack));
    out.extend(integration(&own, ctx.now));
    out.extend(license(&own));
    out.extend(review(&own, ctx.now));
    out.truncate(MAX_TOTAL);
    out
}

fn search(text: &str, kinds: &[Kind]) -> SearchLink {
    SearchLink {
        text: format!("tech:\"{text}\""),
        kinds: kinds.to_vec(),
    }
}

fn listed(repos: &[String]) -> String {
    let shown: Vec<&str> = repos.iter().take(4).map(String::as_str).collect();
    let more = repos.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

fn pull_requests(own: &[&Project]) -> Vec<Recommendation> {
    let mut waiting: Vec<(&Project, u64)> = own
        .iter()
        .filter(|p| !p.repo.archived)
        .filter_map(|p| Some((*p, p.analysis.as_ref()?.open_pulls.filter(|n| *n > 0)?)))
        .collect();
    waiting.sort_by_key(|(p, n)| (std::cmp::Reverse(*n), p.repo.full_name.clone()));
    waiting
        .into_iter()
        .take(MAX_PER_RULE)
        .map(|(p, n)| {
            let shown = if n >= 100 {
                "100+".to_owned()
            } else {
                n.to_string()
            };
            Recommendation {
                techs: Vec::new(),
                activity: None,
                rule: Rule::PullRequests,
                title: format!(
                    "Review {shown} open pull request{} in {}",
                    plural(n),
                    p.repo.name
                ),
                why: "Open pull requests are contributions waiting for an answer.".into(),
                evidence: vec![format!(
                    "GitHub lists {shown} open pull request{}",
                    plural(n)
                )],
                action: "Open the repository and review, merge or close them.".into(),
                repo: Some(p.repo.full_name.clone()),
                search: None,
            }
        })
        .collect()
}

const fn plural(n: u64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn releases(own: &[&Project], now: DateTime<Utc>) -> Vec<Recommendation> {
    own.iter()
        .filter(|p| !p.repo.archived)
        .filter_map(|p| {
            let a = p.analysis.as_ref()?;
            let last = a.releases.iter().find(|r| !r.prerelease)?;
            let published = last.published_at?;
            let commits = a.commits_in(12)?;
            let age = (now - published).num_days();
            (age > RELEASE_AGE_DAYS && commits >= RELEASE_MIN_COMMITS).then(|| Recommendation {
                techs: Vec::new(),
                activity: None,
                rule: Rule::Release,
                title: format!("Consider a new release of {}", p.repo.name),
                why: format!(
                    "There were {commits} commits in the last 12 weeks and the latest release is {age} days old."
                ),
                evidence: vec![
                    format!("latest release {} on {}", last.tag, published.format("%Y-%m-%d")),
                    format!("{commits} commits in 12 weeks (all authors)"),
                ],
                action: "Check whether the recent changes are ready to publish.".into(),
                repo: Some(p.repo.full_name.clone()),
                search: None,
            })
        })
        .take(MAX_PER_RULE)
        .collect()
}

fn learning(stack: &StackProfile, ctx: &Context) -> Vec<Recommendation> {
    let mut out = Vec::new();
    for m in &ctx.local {
        let Some(t) = stack.tech(&m.tech) else {
            continue;
        };
        let why = if stack.recurrent.contains(&t.id) {
            format!(
                "{} is detected in {} of your repositories.",
                t.name,
                t.detected_in.len()
            )
        } else {
            format!("{} is new in your recent repositories.", t.name)
        };
        if m.learning > 0 {
            out.push(Recommendation {
                techs: Vec::new(),
                activity: None,
                rule: Rule::Learning,
                title: format!(
                    "{} course{} or event{} about {} in SENTRI",
                    m.learning,
                    plural(m.learning as u64),
                    plural(m.learning as u64),
                    t.name
                ),
                why: why.clone(),
                evidence: vec![
                    format!("detected in {}", listed(&t.detected_in)),
                    format!("{} matching courses and events stored locally", m.learning),
                ],
                action: "Press Enter to see them in Discover.".into(),
                repo: None,
                search: Some(search(&t.name, &LEARNING_KINDS)),
            });
        }
        if m.collaboration > 0 {
            out.push(Recommendation {
                techs: Vec::new(),
                activity: None,
                rule: Rule::Learning,
                title: format!(
                    "{} open-source or hackathon item{} mention {}",
                    m.collaboration,
                    plural(m.collaboration as u64),
                    t.name
                ),
                why,
                evidence: vec![
                    format!("detected in {}", listed(&t.detected_in)),
                    format!(
                        "{} matching open-source items and hackathons stored locally",
                        m.collaboration
                    ),
                ],
                action: "Press Enter to see them in Discover.".into(),
                repo: None,
                search: Some(search(&t.name, &COLLABORATION_KINDS)),
            });
        }
    }
    out.truncate(MAX_PER_RULE);
    out
}

fn is_interest(ctx: &Context, id: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    ctx.interests.iter().any(|i| *i == id || *i == name)
}

fn recurrent(stack: &StackProfile, ctx: &Context) -> Vec<Recommendation> {
    stack
        .recurrent
        .iter()
        .filter_map(|id| stack.tech(id))
        .filter(|t| !is_interest(ctx, &t.id, &t.name))
        .take(MAX_PER_RULE)
        .map(|t| Recommendation {
            techs: Vec::new(),
            activity: None,
            rule: Rule::Recurrent,
            title: format!("{} is recurrent in your projects", t.name),
            why: format!(
                "It is detected in {} of your {} repositories, but it is not one of your interests.",
                t.detected_in.len(),
                stack.repos
            ),
            evidence: vec![format!("detected in {}", listed(&t.detected_in))],
            action: format!(
                "Add {} to your interests in Settings so related opportunities rank higher.",
                t.name
            ),
            repo: None,
            search: Some(search(&t.name, &[])),
        })
        .collect()
}

fn emerging(stack: &StackProfile) -> Vec<Recommendation> {
    stack
        .emerging
        .iter()
        .filter_map(|id| stack.tech(id))
        .take(MAX_PER_RULE)
        .map(|t| Recommendation {
            techs: Vec::new(),
            activity: None,
            rule: Rule::Emerging,
            title: format!("{} is new in your stack", t.name),
            why: "It only appears in repositories created in the last 6 months.".into(),
            evidence: vec![
                format!("detected in {}", listed(&t.detected_in)),
                t.first_seen.map_or_else(String::new, |f| {
                    format!("oldest of them created {}", f.format("%Y-%m-%d"))
                }),
            ]
            .into_iter()
            .filter(|e| !e.is_empty())
            .collect(),
            action: format!("Look for courses or events about {} to go deeper.", t.name),
            repo: None,
            search: Some(search(&t.name, &LEARNING_KINDS)),
        })
        .collect()
}

/// The first word of a repository name (`shop-api` → `shop`).
fn stem(name: &str) -> Option<String> {
    let stem = name.split(['-', '_', '.']).next()?.to_ascii_lowercase();
    (stem.len() >= 3 && stem != name.to_ascii_lowercase()).then_some(stem)
}

fn frameworks(p: &Project, side: Side) -> Vec<String> {
    p.technologies()
        .iter()
        .filter(|d| d.kind == TechKind::Framework && d.side() == side)
        .filter(|d| d.confidence == super::tech::Confidence::Detected)
        .map(|d| d.name.clone())
        .collect()
}

fn integration(own: &[&Project], now: DateTime<Utc>) -> Vec<Recommendation> {
    let recent: Vec<&&Project> = own
        .iter()
        .filter(|p| {
            !p.repo.archived
                && p.repo
                    .last_push()
                    .is_some_and(|t| now - t <= Duration::days(activity::OCCASIONAL_DAYS))
        })
        .collect();
    let mut out = Vec::new();
    for front in &recent {
        let fe = frameworks(front, Side::Frontend);
        if fe.is_empty() || !frameworks(front, Side::Backend).is_empty() {
            continue;
        }
        for back in &recent {
            let be = frameworks(back, Side::Backend);
            if be.is_empty() || !frameworks(back, Side::Frontend).is_empty() {
                continue;
            }
            let shared_stem =
                stem(&front.repo.name).filter(|s| stem(&back.repo.name).as_ref() == Some(s));
            let shared_topic = front
                .repo
                .topics
                .iter()
                .find(|t| back.repo.topics.contains(t))
                .cloned();
            let Some(link) = shared_stem
                .map(|s| format!("both names start with \"{s}\""))
                .or_else(|| shared_topic.map(|t| format!("both have the topic \"{t}\"")))
            else {
                continue;
            };
            out.push(Recommendation {
                techs: Vec::new(),
                activity: None,
                rule: Rule::Integration,
                title: format!(
                    "{} and {} may form one product",
                    front.repo.name, back.repo.name
                ),
                why: format!("A frontend and a backend that look related: {link}."),
                evidence: vec![
                    format!("{}: {}", front.repo.name, fe.join(", ")),
                    format!("{}: {}", back.repo.name, be.join(", ")),
                ],
                action: "Check that they share API contracts, versions and a deployment setup."
                    .into(),
                repo: Some(front.repo.full_name.clone()),
                search: None,
            });
        }
    }
    out.truncate(MAX_PER_RULE);
    out
}

fn license(own: &[&Project]) -> Vec<Recommendation> {
    let mut missing: Vec<&&Project> = own
        .iter()
        .filter(|p| {
            !p.repo.private
                && !p.repo.archived
                && p.repo.license.is_none()
                && (p.repo.stars > 0 || p.repo.forks > 0)
        })
        .collect();
    missing.sort_by_key(|p| std::cmp::Reverse(p.repo.stars + p.repo.forks));
    missing
        .into_iter()
        .take(MAX_PER_RULE)
        .map(|p| Recommendation {
            techs: Vec::new(),
            activity: None,
            rule: Rule::License,
            title: format!("Add a license to {}", p.repo.name),
            why: "Without a license, others cannot legally reuse or contribute to the code.".into(),
            evidence: vec![
                "GitHub detects no license file".into(),
                format!("public · ★ {} · {} forks", p.repo.stars, p.repo.forks),
            ],
            action: "Choose a license (choosealicense.com) and add a LICENSE file.".into(),
            repo: Some(p.repo.full_name.clone()),
            search: None,
        })
        .collect()
}

fn review(own: &[&Project], now: DateTime<Utc>) -> Vec<Recommendation> {
    let mut stale: Vec<(&&Project, i64)> = own
        .iter()
        .filter(|p| Activity::of(&p.repo, now) == Activity::Inactive)
        .filter(|p| p.repo.open_issues > 0 || p.repo.stars > 0)
        .filter_map(|p| Some((p, activity::days_since_push(&p.repo, now)?)))
        .collect();
    stale.sort_by_key(|(p, _)| std::cmp::Reverse(p.repo.open_issues * 2 + p.repo.stars));
    stale
        .into_iter()
        .take(MAX_PER_RULE)
        .map(|(p, days)| Recommendation {
            techs: Vec::new(),
            activity: None,
            rule: Rule::Review,
            title: format!("Review {}", p.repo.name),
            why: format!("No push for {days} days, but people still see it."),
            evidence: vec![
                p.repo.last_push().map_or_else(String::new, |t| {
                    format!("last push {}", t.format("%Y-%m-%d"))
                }),
                format!(
                    "{} open issues and pull requests · ★ {}",
                    p.repo.open_issues, p.repo.stars
                ),
            ],
            action: "Decide whether to resume it, answer the open issues or archive it on GitHub."
                .into(),
            repo: Some(p.repo.full_name.clone()),
            search: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::repo::{Analysis, Release, Repo};
    use crate::github::tech::{Confidence, Detection, Evidence};

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn ago(days: i64) -> DateTime<Utc> {
        now() - Duration::days(days)
    }

    fn fw(id: &str) -> Detection {
        let t = crate::github::tech::lookup(id).unwrap();
        Detection {
            id: t.id.into(),
            name: t.name.into(),
            kind: t.kind,
            confidence: Confidence::Detected,
            evidence: vec![Evidence::File { path: "x".into() }],
        }
    }

    fn project(name: &str, pushed: i64, techs: Vec<Detection>) -> Project {
        Project {
            repo: Repo {
                full_name: format!("me/{name}"),
                name: name.into(),
                created_at: Some(ago(pushed + 400)),
                pushed_at: Some(ago(pushed)),
                license: Some("MIT".into()),
                ..Repo::default()
            },
            analysis: Some(Analysis {
                technologies: techs,
                ..Analysis::default()
            }),
            ..Project::default()
        }
    }

    fn ctx() -> Context {
        Context {
            now: now(),
            ..Context::default()
        }
    }

    fn rules(recs: &[Recommendation]) -> Vec<Rule> {
        recs.iter().map(|r| r.rule).collect()
    }

    #[test]
    fn every_recommendation_explains_itself() {
        let mut stale = project("old-blog", 400, vec![]);
        stale.repo.open_issues = 3;
        stale.repo.stars = 2;
        let mut unlicensed = project("lib", 5, vec![fw("docker")]);
        unlicensed.repo.license = None;
        unlicensed.repo.stars = 4;
        let mut busy = project("app", 2, vec![fw("docker")]);
        busy.analysis.as_mut().unwrap().open_pulls = Some(2);
        let projects = vec![stale, unlicensed, busy];
        let stack = StackProfile::build(&projects, now());
        let recs = recommend(&projects, &stack, &ctx());
        assert_eq!(
            rules(&recs),
            [
                Rule::PullRequests,
                Rule::Recurrent,
                Rule::License,
                Rule::Review
            ]
        );
        for r in &recs {
            assert!(!r.title.is_empty() && !r.why.is_empty() && !r.action.is_empty());
            assert!(!r.evidence.is_empty(), "{r:?}");
        }
        assert_eq!(recs[0].title, "Review 2 open pull requests in app");
        assert_eq!(recs[3].evidence[0], "last push 2025-11-07");
        assert_eq!(recs[1].search.as_ref().unwrap().text, "tech:\"Docker\"");
    }

    #[test]
    fn nothing_without_evidence() {
        // Quiet but nobody watches it; a fork; an archived repository.
        let lonely = project("notes", 400, vec![]);
        let mut fork = project("fork", 400, vec![]);
        fork.repo.fork = true;
        fork.repo.open_issues = 9;
        let mut archived = project("done", 400, vec![]);
        archived.repo.archived = true;
        archived.repo.stars = 50;
        let projects = vec![lonely, fork, archived];
        let stack = StackProfile::build(&projects, now());
        assert_eq!(recommend(&projects, &stack, &ctx()), vec![]);
    }

    #[test]
    fn known_interests_are_not_recommended_again() {
        let projects = vec![
            project("a", 1, vec![fw("docker")]),
            project("b", 1, vec![fw("docker")]),
        ];
        let stack = StackProfile::build(&projects, now());
        let mut c = ctx();
        c.interests = vec!["docker".into()];
        assert_eq!(recommend(&projects, &stack, &c), vec![]);
    }

    #[test]
    fn learning_uses_local_matches() {
        let projects = vec![
            project("a", 1, vec![fw("docker")]),
            project("b", 1, vec![fw("docker")]),
        ];
        let stack = StackProfile::build(&projects, now());
        assert_eq!(
            techs_to_match(&stack),
            [("docker".to_owned(), "Docker".to_owned())]
        );
        let mut c = ctx();
        c.interests = vec!["docker".into()];
        c.local = vec![LocalMatches {
            tech: "docker".into(),
            learning: 1,
            collaboration: 0,
        }];
        let recs = recommend(&projects, &stack, &c);
        assert_eq!(rules(&recs), [Rule::Learning]);
        assert_eq!(recs[0].title, "1 course or event about Docker in SENTRI");
        assert_eq!(recs[0].search.as_ref().unwrap().kinds, LEARNING_KINDS);
    }

    #[test]
    fn steady_work_after_an_old_release_suggests_another() {
        let mut p = project("cli", 1, vec![]);
        let a = p.analysis.as_mut().unwrap();
        a.releases = vec![Release {
            tag: "v1.0.0".into(),
            name: None,
            published_at: Some(ago(120)),
            prerelease: false,
            url: None,
            summary: None,
        }];
        let mut weekly = vec![0; 52];
        weekly[51] = 6;
        weekly[45] = 6;
        a.weekly_commits = Some(weekly);
        let projects = vec![p.clone()];
        let stack = StackProfile::build(&projects, now());
        let recs = recommend(&projects, &stack, &ctx());
        assert_eq!(rules(&recs), [Rule::Release]);
        assert!(recs[0].why.contains("12 commits"));

        // Without commit statistics nothing is claimed.
        p.analysis.as_mut().unwrap().weekly_commits = None;
        let projects = vec![p];
        assert_eq!(recommend(&projects, &stack, &ctx()), vec![]);
    }

    #[test]
    fn related_frontend_and_backend_suggest_integration() {
        let web = project("shop-web", 3, vec![fw("react")]);
        let api = project("shop-api", 3, vec![fw("axum")]);
        let other = project("blog", 3, vec![fw("express")]);
        let projects = vec![web, api, other];
        let stack = StackProfile::build(&projects, now());
        let recs = recommend(&projects, &stack, &ctx());
        assert_eq!(rules(&recs), [Rule::Integration]);
        assert_eq!(recs[0].title, "shop-web and shop-api may form one product");
        assert_eq!(recs[0].evidence, ["shop-web: React", "shop-api: Axum"]);
        assert_eq!(stem("shop"), None, "a bare name has no stem");
    }
}
