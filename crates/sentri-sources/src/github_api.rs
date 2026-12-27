//! Read-only GitHub REST client for "My Projects", "Open Source" and
//! "Contributions".
//!
//! Only `GET` requests, through [`SafeClient`] (no redirects when a token
//! is attached). Endpoints, all documented at docs.github.com/rest:
//!
//! - `GET /users/{user}/repos?type=owner` — public repositories;
//! - `GET /user/repos?affiliation=owner&visibility=all` — also private ones,
//!   only when the user opted in and configured a token;
//! - `GET /repos/{repo}/languages` — bytes of code per language;
//! - `GET /repos/{repo}/git/trees/{branch}?recursive=1` — file paths;
//! - `GET /repos/{repo}/releases?per_page=5`;
//! - `GET /repos/{repo}/pulls?state=open&per_page=100` — counted;
//! - `GET /repos/{repo}/stats/participation` — 52 weeks of commits
//!   (`202` while GitHub computes it);
//! - manifests from `raw.githubusercontent.com` (not counted against the
//!   API quota);
//! - `GET /users/{user}/starred` (public stars, `star+json` for the date);
//! - `GET /repos/{repo}` — one repository's metadata;
//! - `GET /repos/{repo}/issues?state=all&since=…` — recent issues and pull
//!   requests, counted;
//! - `GET /search/issues` — issues labeled for contributors (search quota);
//! - `GET /search/repositories` — projects similar to yours (search quota);
//! - `GET /repos/{repo}/issues/{n}` — one issue, to refresh saved ones;
//! - `GET /user` and `GET /rate_limit` (free) — to check a token.
//!
//! The API does not say how many stars a project gained, and GitHub's
//! `robots.txt` closes the weekly and monthly pages of Trending to programs.
//! Those lists are read from the JSON files that
//! [`github-trending-api`](https://github.com/isboyjc/github-trending-api)
//! (MIT) publishes every day, on the same raw host as the manifests.
//!
//! The token is sent only to the configured API and raw hosts, never
//! logged and never stored by this module.

use chrono::{DateTime, Utc};
use sentri_core::github::oss::{RecentActivity, plain_summary};
use sentri_core::github::{Issue, Period, Release, Repo, Trend};
use serde_json::Value;
use url::Url;

use crate::http::{FetchError, QuotaResource, RateLimit, SafeClient, Validators};

pub const API: &str = "https://api.github.com/";
pub const RAW: &str = "https://raw.githubusercontent.com/";
/// Repositories per listing page (GitHub's maximum).
pub const PER_PAGE: usize = 100;
/// Releases kept per repository.
pub const RELEASES: usize = 5;
/// The repository that publishes GitHub Trending as JSON, and its branch.
pub const TRENDING_REPO: &str = "isboyjc/github-trending-api";
const TRENDING_BRANCH: &str = "main";
const TRENDING_MAX_BYTES: usize = 1024 * 1024;
/// A trending list older than this is refused: the publisher stopped.
pub const TRENDING_MAX_AGE_DAYS: i64 = 7;

/// Which listing to request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Public repositories of the user (no token needed).
    Public,
    /// Every repository the token's user owns, private included.
    IncludePrivate,
}

/// One answer and the quota left after it.
#[derive(Debug, Clone)]
pub struct Answer<T> {
    pub value: T,
    pub validators: Validators,
    pub rate_limit: Option<RateLimit>,
}

#[derive(Clone)]
pub struct GitHubApi {
    http: SafeClient,
    api: Url,
    raw: Url,
    token: Option<String>,
}

/// Never prints the token, only whether there is one.
impl std::fmt::Debug for GitHubApi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitHubApi")
            .field("api", &self.api.as_str())
            .field("raw", &self.raw.as_str())
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .finish_non_exhaustive()
    }
}

fn parse_error(e: impl std::fmt::Display) -> FetchError {
    FetchError::Forbidden(format!("unexpected GitHub response: {e}"))
}

fn date(v: &Value, key: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.get(key)?.as_str()?)
        .ok()
        .map(|d| d.to_utc())
}

fn text(v: &Value, key: &str, max: usize) -> Option<String> {
    sentri_core::text::clean_opt(v.get(key)?.as_str(), max)
}

fn number(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// A repository object from a listing; `None` when essential fields are
/// missing or URLs are not `https://github.com/…`.
pub fn parse_repo(v: &Value) -> Option<Repo> {
    let full_name = text(v, "full_name", 140)?;
    let html_url = v.get("html_url")?.as_str()?;
    if !html_url.starts_with("https://") {
        return None;
    }
    Some(Repo {
        id: v.get("id")?.as_i64()?,
        name: text(v, "name", 100)?,
        full_name,
        description: text(v, "description", 300),
        html_url: html_url.to_owned(),
        language: text(v, "language", 40),
        topics: v
            .get("topics")
            .and_then(Value::as_array)
            .map(|t| {
                t.iter()
                    .filter_map(Value::as_str)
                    .map(|s| sentri_core::text::clean(s, 50))
                    .filter(|s| !s.is_empty())
                    .take(20)
                    .collect()
            })
            .unwrap_or_default(),
        fork: v.get("fork").and_then(Value::as_bool).unwrap_or(false),
        archived: v.get("archived").and_then(Value::as_bool).unwrap_or(false),
        private: v.get("private").and_then(Value::as_bool).unwrap_or(false),
        default_branch: text(v, "default_branch", 100).unwrap_or_else(|| "main".into()),
        license: v
            .get("license")
            .and_then(|l| text(l, "spdx_id", 40))
            .filter(|id| id != "NOASSERTION"),
        created_at: date(v, "created_at"),
        updated_at: date(v, "updated_at"),
        pushed_at: date(v, "pushed_at"),
        stars: number(v, "stargazers_count"),
        forks: number(v, "forks_count"),
        open_issues: number(v, "open_issues_count"),
    })
}

fn json(body: &[u8]) -> Result<Value, FetchError> {
    serde_json::from_slice(body).map_err(parse_error)
}

impl GitHubApi {
    /// `token` raises the quota (5000 instead of 60 requests per hour) and
    /// is required for private repositories.
    pub fn new(http: SafeClient, token: Option<String>) -> Self {
        Self::with_bases(http, API, RAW, token).expect("valid built-in URLs")
    }

    /// Other hosts (GitHub Enterprise, or a mock server in tests).
    pub fn with_bases(
        http: SafeClient,
        api: &str,
        raw: &str,
        token: Option<String>,
    ) -> Result<Self, FetchError> {
        let parse = |u: &str| Url::parse(u).map_err(|e| FetchError::Forbidden(e.to_string()));
        Ok(Self {
            http,
            api: parse(api)?,
            raw: parse(raw)?,
            token: token.filter(|t| !t.trim().is_empty()),
        })
    }

    pub const fn has_token(&self) -> bool {
        self.token.is_some()
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut h = vec![("x-github-api-version", "2022-11-28".to_owned())];
        if let Some(token) = &self.token {
            h.push(("authorization", format!("Bearer {token}")));
        }
        h
    }

    /// `segments` are percent-encoded one by one (names cannot inject paths).
    fn url(&self, segments: &[&str], query: &[(&str, &str)]) -> Url {
        let mut url = self.api.clone();
        {
            let mut path = url.path_segments_mut().expect("https base");
            path.pop_if_empty();
            for s in segments {
                for part in s.split('/') {
                    path.push(part);
                }
            }
        }
        if !query.is_empty() {
            let mut q = url.query_pairs_mut();
            for (k, v) in query {
                q.append_pair(k, v);
            }
        }
        url
    }

    async fn get(&self, url: &Url, validators: &Validators) -> Result<Answer<Value>, FetchError> {
        let page = self.http.get_api(url, &self.headers(), validators).await?;
        let value = if page.body.is_empty() {
            Value::Null
        } else {
            json(&page.body)?
        };
        Ok(Answer {
            value,
            validators: page.validators,
            rate_limit: page.rate_limit,
        })
    }

    /// The URL of a listing page (also the key of its cached validators).
    pub fn repos_url(&self, user: &str, visibility: Visibility, page: usize) -> Url {
        let per_page = PER_PAGE.to_string();
        let page = page.to_string();
        match visibility {
            Visibility::Public => self.url(
                &["users", user, "repos"],
                &[
                    ("type", "owner"),
                    ("sort", "pushed"),
                    ("per_page", &per_page),
                    ("page", &page),
                ],
            ),
            Visibility::IncludePrivate => self.url(
                &["user", "repos"],
                &[
                    ("affiliation", "owner"),
                    ("visibility", "all"),
                    ("sort", "pushed"),
                    ("per_page", &per_page),
                    ("page", &page),
                ],
            ),
        }
    }

    /// One listing page. Repositories owned by someone other than `user`
    /// (possible with a token of another account) are dropped.
    pub async fn repos_page(
        &self,
        user: &str,
        visibility: Visibility,
        page: usize,
        validators: &Validators,
    ) -> Result<Answer<Vec<Repo>>, FetchError> {
        if visibility == Visibility::IncludePrivate && self.token.is_none() {
            return Err(FetchError::Forbidden(
                "private repositories need a token".into(),
            ));
        }
        let answer = self
            .get(&self.repos_url(user, visibility, page), validators)
            .await?;
        let items = answer
            .value
            .as_array()
            .ok_or_else(|| parse_error("expected a list of repositories"))?;
        let repos = items
            .iter()
            .filter(|r| {
                r.get("owner")
                    .and_then(|o| o.get("login"))
                    .and_then(Value::as_str)
                    .is_none_or(|login| login.eq_ignore_ascii_case(user))
            })
            .filter_map(parse_repo)
            .collect();
        Ok(Answer {
            value: repos,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// Bytes of code per language, largest first.
    pub async fn languages(&self, repo: &str) -> Result<Answer<Vec<(String, u64)>>, FetchError> {
        let answer = self
            .get(
                &self.url(&["repos", repo, "languages"], &[]),
                &Validators::default(),
            )
            .await?;
        let mut langs: Vec<(String, u64)> = answer
            .value
            .as_object()
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| Some((sentri_core::text::clean(k, 40), v.as_u64()?)))
                    .filter(|(k, _)| !k.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        langs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        Ok(Answer {
            value: langs,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// File paths of the default branch and whether GitHub truncated them.
    pub async fn tree(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Answer<(Vec<String>, bool)>, FetchError> {
        let url = self.url(&["repos", repo, "git", "trees"], &[]);
        // The branch is one segment (it may contain `/`, which must stay
        // encoded rather than become a path).
        let mut url = url;
        url.path_segments_mut().expect("https base").push(branch);
        url.query_pairs_mut().append_pair("recursive", "1");
        let answer = self.get(&url, &Validators::default()).await?;
        let truncated = answer
            .value
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let paths = answer
            .value
            .get("tree")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter(|e| e.get("type").and_then(Value::as_str) == Some("blob"))
                    .filter_map(|e| e.get("path")?.as_str())
                    .filter(|p| p.len() <= 300)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        Ok(Answer {
            value: (paths, truncated),
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    pub async fn releases(&self, repo: &str) -> Result<Answer<Vec<Release>>, FetchError> {
        self.latest_releases(repo, RELEASES).await
    }

    /// Open pull requests, counted on one page (100 means "100 or more").
    pub async fn open_pulls(&self, repo: &str) -> Result<Answer<u64>, FetchError> {
        let url = self.url(
            &["repos", repo, "pulls"],
            &[("state", "open"), ("per_page", "100")],
        );
        let answer = self.get(&url, &Validators::default()).await?;
        let count = answer.value.as_array().map_or(0, |a| a.len() as u64);
        Ok(Answer {
            value: count,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// Commits per week by all authors (52 weeks, oldest first); `None`
    /// while GitHub is still computing them (`202`).
    pub async fn participation(&self, repo: &str) -> Result<Answer<Option<Vec<u32>>>, FetchError> {
        let url = self.url(&["repos", repo, "stats", "participation"], &[]);
        let answer = self.get(&url, &Validators::default()).await?;
        let weeks = answer.value.get("all").and_then(Value::as_array).map(|w| {
            w.iter()
                .map(|n| n.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0))
                .collect::<Vec<u32>>()
        });
        Ok(Answer {
            value: weeks.filter(|w| !w.is_empty()),
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// A text file of the default branch, or `None` when it is too large or
    /// not text. The token is sent only for private repositories.
    pub async fn raw_file(
        &self,
        repo: &str,
        branch: &str,
        path: &str,
        private: bool,
        max_bytes: usize,
    ) -> Result<Option<String>, FetchError> {
        let mut url = self.raw.clone();
        {
            let mut segments = url.path_segments_mut().expect("https base");
            segments.pop_if_empty();
            for part in repo.split('/') {
                segments.push(part);
            }
            segments.push(branch);
            for part in path.split('/') {
                segments.push(part);
            }
        }
        let fetched = match (&self.token, private) {
            (Some(token), true) => {
                self.http
                    .get_with(&url, &[("authorization", format!("Bearer {token}"))])
                    .await?
            }
            _ => self.http.get(&url).await?,
        };
        if fetched.body.len() > max_bytes {
            return Ok(None);
        }
        Ok(String::from_utf8(fetched.body).ok())
    }
}

/// A repository with when it was starred (`starred_at` comes with
/// `application/vnd.github.star+json`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starred {
    pub repo: Repo,
    pub starred_at: Option<DateTime<Utc>>,
}

/// One page of stars.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StarPage {
    /// Public repositories of others.
    pub stars: Vec<Starred>,
    /// Items GitHub returned before filtering (a page under
    /// [`PER_PAGE`] is the last).
    pub listed: usize,
}

/// One page of issue search.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchPage {
    /// Matches GitHub counted (it returns at most 1000).
    pub total: u64,
    /// GitHub stopped the search early; some matches may be missing.
    pub incomplete: bool,
    pub issues: Vec<Issue>,
    /// Pull requests dropped despite `is:issue`.
    pub pulls_skipped: usize,
}

/// The repository part of an issue or pull request URL
/// (`https://github.com/{owner}/{name}/issues/{n}`).
fn repo_of(html_url: &str) -> Option<String> {
    let path = html_url.strip_prefix("https://github.com/")?;
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    (valid(owner) && valid(name)).then(|| format!("{owner}/{name}"))
}

/// An issue object (search or issues endpoints); `None` for pull requests
/// and malformed items.
pub fn parse_issue(v: &Value) -> Option<Issue> {
    if v.get("pull_request").is_some() {
        return None;
    }
    let url = v.get("html_url")?.as_str()?;
    let repo = repo_of(url)?;
    Some(Issue {
        id: v.get("id")?.as_i64()?,
        number: v.get("number")?.as_u64()?,
        repo,
        title: text(v, "title", 200)?,
        excerpt: v
            .get("body")
            .and_then(Value::as_str)
            .and_then(|b| plain_summary(b, 280)),
        url: url.chars().take(300).collect(),
        labels: v
            .get("labels")
            .and_then(Value::as_array)
            .map(|labels| {
                labels
                    .iter()
                    .filter_map(|l| text(l, "name", 50))
                    .take(15)
                    .collect()
            })
            .unwrap_or_default(),
        comments: number(v, "comments"),
        assignees: v.get("assignees").and_then(Value::as_array).map_or_else(
            || u32::from(v.get("assignee").is_some_and(|a| !a.is_null())),
            |a| u32::try_from(a.len()).unwrap_or(u32::MAX),
        ),
        open: v.get("state").and_then(Value::as_str) == Some("open"),
        created_at: date(v, "created_at"),
        updated_at: date(v, "updated_at"),
    })
}

/// Counts issues and pull requests from one page of
/// `GET /repos/{repo}/issues?state=all&since=…` (newest updates first).
pub fn count_recent(items: &[Value], since: DateTime<Utc>, days: u32) -> RecentActivity {
    let after = |v: Option<DateTime<Utc>>| v.is_some_and(|t| t >= since);
    let mut recent = RecentActivity {
        days,
        capped: items.len() >= PER_PAGE,
        ..RecentActivity::default()
    };
    let mut people = std::collections::BTreeSet::new();
    for item in items {
        let opened = after(date(item, "created_at"));
        if let Some(pr) = item.get("pull_request") {
            recent.pulls_opened += u32::from(opened);
            recent.pulls_merged += u32::from(after(date(pr, "merged_at")));
        } else {
            recent.issues_opened += u32::from(opened);
            recent.issues_closed += u32::from(after(date(item, "closed_at")));
        }
        if opened
            && let Some(login) = item
                .get("user")
                .and_then(|u| u.get("login"))
                .and_then(Value::as_str)
        {
            people.insert(login.to_ascii_lowercase());
        }
    }
    recent.people = u32::try_from(people.len()).unwrap_or(u32::MAX);
    recent
}

/// Where a trending list lives in [`TRENDING_REPO`]: all languages, or one
/// as GitHub names it in URLs (`C++` is `c++`, `Jupyter Notebook` is
/// `jupyter-notebook`).
pub fn trending_path(period: Period, language: Option<&str>) -> String {
    let folder = match period {
        Period::Week => "weekly",
        Period::Month => "monthly",
    };
    let name = language.map_or_else(
        || "all".to_owned(),
        |l| l.trim().to_lowercase().replace([' ', '/'], "-"),
    );
    format!("data/{folder}/{name}.json")
}

/// "7,764" as a number.
fn grouped(v: &Value, key: &str) -> Option<u64> {
    match v.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.replace([',', ' '], "").parse().ok(),
        _ => None,
    }
}

/// A trending list. Items without a repository URL or the stars gained are
/// dropped; a list too old to be "this week" is an error.
pub fn parse_trending(
    body: &str,
    period: Period,
    now: DateTime<Utc>,
) -> Result<Vec<Trend>, FetchError> {
    let v = json(body.as_bytes())?;
    let published = v
        .get("pubDate")
        .and_then(Value::as_str)
        .and_then(|d| DateTime::parse_from_rfc2822(d).ok())
        .ok_or_else(|| parse_error("trending list without a date"))?;
    if now - published.to_utc() > chrono::Duration::days(TRENDING_MAX_AGE_DAYS) {
        return Err(parse_error(format!(
            "the trending list stopped at {}",
            published.format("%Y-%m-%d")
        )));
    }
    let items = v
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(|| parse_error("expected trending repositories"))?;
    Ok(items
        .iter()
        .filter_map(|item| {
            let full_name = repo_of(item.get("url")?.as_str()?)?;
            Some(Trend {
                repo: Repo {
                    name: full_name.split('/').nth(1)?.to_owned(),
                    html_url: format!("https://github.com/{full_name}"),
                    full_name,
                    description: text(item, "description", 300),
                    language: text(item, "language", 40),
                    stars: grouped(item, "stars").unwrap_or(0),
                    forks: grouped(item, "forks").unwrap_or(0),
                    ..Repo::default()
                },
                period,
                gained: grouped(item, "addStars")?,
            })
        })
        .collect())
}

fn parse_release(r: &Value) -> Option<Release> {
    if r.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return None;
    }
    Some(Release {
        tag: text(r, "tag_name", 80)?,
        name: text(r, "name", 120),
        published_at: date(r, "published_at"),
        prerelease: r
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        url: r
            .get("html_url")
            .and_then(Value::as_str)
            .filter(|u| u.starts_with("https://"))
            .map(|u| u.chars().take(300).collect()),
        summary: r
            .get("body")
            .and_then(Value::as_str)
            .and_then(|b| plain_summary(b, 200)),
    })
}

/// Open Source and Contributions endpoints (all `GET`, all documented).
impl GitHubApi {
    /// A page of the user's public stars, most recent first (also the key
    /// of its cached validators). Needs no token and no permission.
    pub fn starred_url(&self, user: &str, page: usize) -> Url {
        self.url(
            &["users", user, "starred"],
            &[
                ("sort", "created"),
                ("direction", "desc"),
                ("per_page", &PER_PAGE.to_string()),
                ("page", &page.to_string()),
            ],
        )
    }

    /// One page of stars. Private repositories and the user's own are
    /// dropped (those belong to My Projects).
    pub async fn starred_page(
        &self,
        user: &str,
        page: usize,
        validators: &Validators,
    ) -> Result<Answer<StarPage>, FetchError> {
        let url = self.starred_url(user, page);
        let fetched = self
            .http
            .get_api_as(
                &url,
                &self.headers(),
                validators,
                "application/vnd.github.star+json",
            )
            .await?;
        let value = json(&fetched.body)?;
        let items = value
            .as_array()
            .ok_or_else(|| parse_error("expected a list of starred repositories"))?;
        let stars = items
            .iter()
            .filter_map(|item| {
                // With the star media type each item wraps the repository.
                let (repo, at) = match item.get("repo") {
                    Some(repo) => (repo, date(item, "starred_at")),
                    None => (item, None),
                };
                let repo = parse_repo(repo)?;
                let own = repo
                    .full_name
                    .split('/')
                    .next()
                    .is_some_and(|o| o.eq_ignore_ascii_case(user));
                (!repo.private && !own).then_some(Starred {
                    repo,
                    starred_at: at,
                })
            })
            .collect();
        Ok(Answer {
            value: StarPage {
                stars,
                listed: items.len(),
            },
            validators: fetched.validators,
            rate_limit: fetched.rate_limit,
        })
    }

    pub fn repo_url(&self, repo: &str) -> Url {
        self.url(&["repos", repo], &[])
    }

    /// One repository's metadata.
    pub async fn repo(
        &self,
        repo: &str,
        validators: &Validators,
    ) -> Result<Answer<Repo>, FetchError> {
        let answer = self.get(&self.repo_url(repo), validators).await?;
        let value =
            parse_repo(&answer.value).ok_or_else(|| parse_error("expected a repository"))?;
        Ok(Answer {
            value,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// The latest `count` published releases (drafts are never listed
    /// without push access, and dropped anyway).
    pub async fn latest_releases(
        &self,
        repo: &str,
        count: usize,
    ) -> Result<Answer<Vec<Release>>, FetchError> {
        let per_page = count.clamp(1, PER_PAGE).to_string();
        let url = self.url(&["repos", repo, "releases"], &[("per_page", &per_page)]);
        let answer = self.get(&url, &Validators::default()).await?;
        let releases = answer
            .value
            .as_array()
            .map(|list| list.iter().filter_map(parse_release).collect())
            .unwrap_or_default();
        Ok(Answer {
            value: releases,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// Issues and pull requests updated in the last `days` days, counted
    /// from one page (100 items; more means the counts are lower bounds).
    pub async fn recent_activity(
        &self,
        repo: &str,
        days: u32,
        now: DateTime<Utc>,
    ) -> Result<Answer<RecentActivity>, FetchError> {
        let since = now - chrono::Duration::days(i64::from(days));
        let since_text = since.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let url = self.url(
            &["repos", repo, "issues"],
            &[
                ("state", "all"),
                ("since", &since_text),
                ("sort", "updated"),
                ("direction", "desc"),
                ("per_page", &PER_PAGE.to_string()),
            ],
        );
        let answer = self.get(&url, &Validators::default()).await?;
        let items = answer.value.as_array().map_or(&[][..], Vec::as_slice);
        Ok(Answer {
            value: count_recent(items, since, days),
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// The URL of an issue search (also the key of its validators):
    /// freshest first, one page.
    pub fn search_url(&self, query: &str, per_page: usize) -> Url {
        self.url(
            &["search", "issues"],
            &[
                ("q", query),
                ("sort", "updated"),
                ("order", "desc"),
                ("per_page", &per_page.clamp(1, PER_PAGE).to_string()),
            ],
        )
    }

    /// One page of issue search. Counts against GitHub's separate search
    /// quota (10 per minute without a token, 30 with one).
    pub async fn search_issues(
        &self,
        query: &str,
        per_page: usize,
        validators: &Validators,
    ) -> Result<Answer<SearchPage>, FetchError> {
        let answer = self
            .get(&self.search_url(query, per_page), validators)
            .await?;
        let items = answer
            .value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| parse_error("expected search results"))?;
        let issues: Vec<Issue> = items.iter().filter_map(parse_issue).collect();
        let pulls_skipped = items
            .iter()
            .filter(|i| i.get("pull_request").is_some())
            .count();
        Ok(Answer {
            value: SearchPage {
                total: number(&answer.value, "total_count"),
                incomplete: answer
                    .value
                    .get("incomplete_results")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                issues,
                pulls_skipped,
            },
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// GitHub Trending of a period, for every language or one. Costs no API
    /// quota. A language without a list is empty.
    pub async fn trending(
        &self,
        period: Period,
        language: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<Vec<Trend>, FetchError> {
        let path = trending_path(period, language);
        match self
            .raw_file(
                TRENDING_REPO,
                TRENDING_BRANCH,
                &path,
                false,
                TRENDING_MAX_BYTES,
            )
            .await
        {
            Ok(Some(body)) => parse_trending(&body, period, now),
            Ok(None) => Err(parse_error("trending list too large or not text")),
            Err(FetchError::Status(404)) if language.is_some() => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// One page of repository search, most stars first. Counts against the
    /// search quota.
    pub async fn search_repos(
        &self,
        query: &str,
        per_page: usize,
    ) -> Result<Answer<Vec<Repo>>, FetchError> {
        let url = self.url(
            &["search", "repositories"],
            &[
                ("q", query),
                ("sort", "stars"),
                ("order", "desc"),
                ("per_page", &per_page.clamp(1, PER_PAGE).to_string()),
            ],
        );
        let answer = self.get(&url, &Validators::default()).await?;
        let items = answer
            .value
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| parse_error("expected search results"))?;
        Ok(Answer {
            value: items
                .iter()
                .filter_map(parse_repo)
                .filter(|r| !r.private)
                .collect(),
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    pub fn issue_url(&self, repo: &str, number: u64) -> Url {
        self.url(&["repos", repo, "issues", &number.to_string()], &[])
    }

    /// One issue, to refresh a saved opportunity (state, assignment).
    /// `None` when it turned out to be a pull request.
    pub async fn issue(
        &self,
        repo: &str,
        number: u64,
        validators: &Validators,
    ) -> Result<Answer<Option<Issue>>, FetchError> {
        let answer = self.get(&self.issue_url(repo, number), validators).await?;
        Ok(Answer {
            value: parse_issue(&answer.value),
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// The login the token belongs to (`GET /user`; needs a token).
    pub async fn whoami(&self) -> Result<Answer<String>, FetchError> {
        let answer = self
            .get(&self.url(&["user"], &[]), &Validators::default())
            .await?;
        let login =
            text(&answer.value, "login", 40).ok_or_else(|| parse_error("expected a user"))?;
        Ok(Answer {
            value: login,
            validators: answer.validators,
            rate_limit: answer.rate_limit,
        })
    }

    /// Current quotas (`GET /rate_limit`, which costs none): core and
    /// search.
    pub async fn rate_limits(&self) -> Result<(Option<RateLimit>, Option<RateLimit>), FetchError> {
        let answer = self
            .get(&self.url(&["rate_limit"], &[]), &Validators::default())
            .await?;
        let read = |name: &str, resource: QuotaResource| -> Option<RateLimit> {
            let r = answer.value.get("resources")?.get(name)?;
            Some(RateLimit {
                limit: r.get("limit")?.as_i64()?,
                remaining: r.get("remaining")?.as_i64()?,
                reset: DateTime::from_timestamp(r.get("reset")?.as_i64()?, 0)?,
                resource,
            })
        };
        Ok((
            read("core", QuotaResource::Core),
            read("search", QuotaResource::Search),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_repository_objects_defensively() {
        let v = json!({
            "id": 7, "name": "sentri", "full_name": "me/sentri",
            "html_url": "https://github.com/me/sentri", "description": "TUI\u{1b}[31m radar",
            "language": "Rust", "topics": ["tui", ""], "fork": false, "archived": false,
            "private": false, "default_branch": "dev", "license": {"spdx_id": "NOASSERTION"},
            "created_at": "2026-01-01T00:00:00Z", "pushed_at": "2026-12-01T00:00:00Z",
            "stargazers_count": 3, "forks_count": 1, "open_issues_count": 2
        });
        let r = parse_repo(&v).unwrap();
        assert_eq!(r.full_name, "me/sentri");
        assert_eq!(r.description.as_deref(), Some("TUI[31m radar"));
        assert_eq!(r.topics, ["tui"]);
        assert_eq!(r.license, None);
        assert_eq!(r.default_branch, "dev");
        assert_eq!((r.stars, r.forks, r.open_issues), (3, 1, 2));
        assert!(
            parse_repo(
                &json!({"id": 1, "name": "x", "full_name": "a/x", "html_url": "javascript:1"})
            )
            .is_none()
        );
        assert!(parse_repo(&json!({"name": "x"})).is_none());
    }

    #[test]
    fn trending_lists_say_the_stars_gained_and_refuse_old_data() {
        let now = DateTime::parse_from_rfc3339("2026-12-27T20:00:00Z")
            .unwrap()
            .to_utc();
        let body = json!({
            "pubDate": "Sun, 27 Dec 2026 18:23:25 GMT",
            "items": [
                {"title": "google/GNM", "url": "https://github.com/google/GNM",
                 "description": "Human models", "language": "Python",
                 "stars": "10,480", "forks": "972", "addStars": "7,764"},
                {"title": "x", "url": "https://evil.example/a/b", "addStars": "9"},
                {"title": "a/b", "url": "https://github.com/a/b", "addStars": ""}
            ]
        })
        .to_string();
        let list = parse_trending(&body, Period::Week, now).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].repo.full_name, "google/GNM");
        assert_eq!(list[0].repo.html_url, "https://github.com/google/GNM");
        assert_eq!((list[0].repo.stars, list[0].gained), (10_480, 7_764));
        let later = now + chrono::Duration::days(TRENDING_MAX_AGE_DAYS + 1);
        let error = parse_trending(&body, Period::Week, later).unwrap_err();
        assert!(error.to_string().contains("2026-12-27"), "{error}");
        assert_eq!(
            trending_path(Period::Month, Some("Jupyter Notebook")),
            "data/monthly/jupyter-notebook.json"
        );
        assert_eq!(trending_path(Period::Week, None), "data/weekly/all.json");
    }

    #[test]
    fn urls_encode_names_and_choose_the_listing() {
        let api = GitHubApi::new(SafeClient::new(crate::HttpLimits::default()).unwrap(), None);
        let public = api.repos_url("me", Visibility::Public, 2);
        assert_eq!(
            public.as_str(),
            "https://api.github.com/users/me/repos?type=owner&sort=pushed&per_page=100&page=2"
        );
        let private = api.repos_url("me", Visibility::IncludePrivate, 1);
        assert!(
            private
                .as_str()
                .starts_with("https://api.github.com/user/repos?affiliation=owner&visibility=all")
        );
        let odd = api.url(&["repos", "me/x", "languages"], &[]);
        assert_eq!(odd.path(), "/repos/me/x/languages");
        let evil = api.url(&["users", "..", "repos"], &[]);
        assert!(!evil.path().contains("/../"), "{}", evil.path());
    }
}
