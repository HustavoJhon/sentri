//! GitHub › My Projects: synchronization and the offline view.
//!
//! [`Sentri::github_projects`] reads only SQLite, so the section opens
//! instantly and works offline. [`Sentri::sync_github`] talks to GitHub:
//!
//! 1. lists repositories with conditional requests (`ETag` per page);
//! 2. records today's stars, forks and open issues (growth history);
//! 3. in [`SyncMode::Full`], analyzes repositories whose `pushed_at`
//!    changed or whose analysis is a week old — serially, as GitHub asks,
//!    and only while the quota keeps a reserve. The rest stays pending for
//!    the next sync.
//!
//! Failures back off like sources do; a rate limit waits until GitHub's
//! reset time. Only `GET` requests are made.

use chrono::{DateTime, Duration, Utc};
use sentri_core::github::{
    Analysis, Exclusions, Project, Recommendation, StackProfile, TechProfile, insights, tech,
};
use sentri_core::{FeedQuery, FeedView, SortOrder};
use sentri_sources::github_api::{Answer, PER_PAGE};
use sentri_sources::{FetchError, GitHubApi, RateLimit, Validators, Visibility};
use sentri_storage::{ExclusionKind, GitHubSync, HttpValidators};

use crate::secrets::{Token, TokenSource};
use crate::{AppError, GitHubSignals, Sentri};

/// Opening the section syncs when the last sync is older than this, by
/// default (`github.auto_sync_hours`).
pub const AUTO_SYNC_HOURS: u32 = 6;
/// Startup refreshes the listing (for ranking signals) at most this often.
pub const LIST_REFRESH_HOURS: i64 = 24;
/// An unchanged repository is analyzed again after this many days.
pub const REANALYZE_DAYS: i64 = 7;
/// Commit statistics GitHub was still computing are asked again after this.
pub const STATS_RETRY_HOURS: i64 = 1;
/// API requests one analysis makes (tree, languages, releases, pull
/// requests, participation). Manifests come from the raw host.
pub const REQUESTS_PER_REPO: i64 = 5;
/// Quota left untouched for the rest of SENTRI and the user's own tools.
pub const QUOTA_RESERVE: i64 = 10;
/// Listing pages read at most (100 repositories each).
pub const MAX_PAGES: usize = 10;

/// How much a sync does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    /// Repository list and counters only (one request per 100 repos).
    ListOnly,
    /// The list, then the analysis of what changed.
    Full,
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncReport {
    pub listed: usize,
    /// GitHub confirmed the listing had not changed.
    pub not_modified: bool,
    pub analyzed: usize,
    /// Repositories still waiting for an analysis.
    pub pending: usize,
    /// Repositories that could not be analyzed (and why, briefly).
    pub failed: Vec<String>,
    /// Why analysis stopped early ("quota").
    pub stopped: Option<String>,
    pub rate_limit: Option<RateLimit>,
}

impl SyncReport {
    /// One line for the status bar.
    pub fn summary(&self) -> String {
        let mut parts = vec![if self.not_modified {
            format!("{} repositories, unchanged", self.listed)
        } else {
            format!("{} repositories", self.listed)
        }];
        if self.analyzed > 0 {
            parts.push(format!("{} analyzed", self.analyzed));
        }
        if self.pending > 0 {
            parts.push(format!("{} pending", self.pending));
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} failed", self.failed.len()));
        }
        if let Some(reason) = &self.stopped {
            parts.push(reason.clone());
        }
        if let Some(q) = self.rate_limit {
            parts.push(format!("quota {}/{}", q.remaining, q.limit));
        }
        parts.join(" · ")
    }
}

/// The token as the interface may show it: where it comes from, never
/// its value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenStatus {
    /// `[github] token_env`, when configured.
    pub variable: Option<String>,
    /// Where the token in use was found; `None` without a token.
    pub source: Option<TokenSource>,
    /// Why the keyring could not be read (locked, unavailable), when that
    /// matters: no other token was found.
    pub keyring_problem: Option<String>,
}

impl TokenStatus {
    pub const fn present(&self) -> bool {
        self.source.is_some()
    }
}

/// The token to use and the status to show.
#[derive(Debug, Clone, Default)]
pub struct ResolvedToken {
    pub token: Option<Token>,
    pub status: TokenStatus,
}

/// What GitHub says about a token: whose it is and the quotas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenCheck {
    /// `None` when checked without a token.
    pub login: Option<String>,
    pub core: Option<RateLimit>,
    pub search: Option<RateLimit>,
}

/// Everything the My Projects section shows, read from SQLite.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectsView {
    /// The configured username (`None` when not configured).
    pub account: Option<String>,
    /// Every repository, excluded ones too (so they can be included again).
    pub projects: Vec<Project>,
    /// Without excluded repositories and technologies.
    pub stack: StackProfile,
    /// What the feed matches (tiers), without exclusions.
    pub profile: TechProfile,
    pub exclusions: Exclusions,
    pub recommendations: Vec<Recommendation>,
    pub sync: GitHubSync,
    pub token: TokenStatus,
    pub include_private: bool,
    pub now: DateTime<Utc>,
}

impl ProjectsView {
    /// Repositories waiting for (or with an outdated) analysis.
    pub fn pending(&self) -> usize {
        self.projects
            .iter()
            .filter(|p| !p.repo.fork && p.missing_since.is_none() && !p.analysis_current())
            .count()
    }
}

/// Repositories and stack the analysis uses: without excluded repositories
/// and technologies.
pub(crate) fn analysis_input(
    projects: Vec<Project>,
    exclusions: &Exclusions,
    now: DateTime<Utc>,
) -> (Vec<Project>, StackProfile) {
    let analyzed = exclusions.projects(projects);
    let stack = exclusions.stack(StackProfile::build(&analyzed, now));
    (analyzed, stack)
}

fn needs_analysis(p: &Project, now: DateTime<Utc>) -> bool {
    if p.repo.fork || p.missing_since.is_some() {
        return false;
    }
    let Some(a) = &p.analysis else { return true };
    let age = a.analyzed_at.map_or(Duration::MAX, |t| now - t);
    !p.analysis_current()
        || age > Duration::days(REANALYZE_DAYS)
        || (a.weekly_commits.is_none() && age > Duration::hours(STATS_RETRY_HOURS))
}

/// First day of snapshots worth loading: growth never looks further back.
fn growth_since(now: DateTime<Utc>) -> chrono::NaiveDate {
    (now - chrono::Duration::days(sentri_core::github::activity::GROWTH_WINDOW_DAYS)).date_naive()
}

/// Keeps the last quota headers seen.
pub(crate) fn note_quota<T>(quota: &mut Option<RateLimit>, answer: &Answer<T>) {
    if answer.rate_limit.is_some() {
        *quota = answer.rate_limit;
    }
}

/// When GitHub said to try again, for a rate-limit error.
pub(crate) fn retry_at(error: &AppError) -> Option<DateTime<Utc>> {
    match error {
        AppError::Http(FetchError::RateLimited { retry_at, .. }) => *retry_at,
        _ => None,
    }
}

impl Sentri {
    /// The configured, valid username, lowercase.
    pub fn github_account(&self) -> Option<String> {
        self.config()
            .github
            .username
            .as_deref()
            .filter(|u| crate::profile::valid_username(u))
            .map(str::to_ascii_lowercase)
    }

    /// The token: `token_env` first, then the system keyring (never with
    /// an unlock prompt unless `prompt`). See [`crate::secrets`].
    pub async fn github_token(&self, prompt: bool) -> ResolvedToken {
        let config = self.config();
        let variable = config.github.token_env.clone();
        if let (Some(name), Some(token)) = (
            &variable,
            config.github.token().as_deref().and_then(Token::new),
        ) {
            return ResolvedToken {
                token: Some(token),
                status: TokenStatus {
                    source: Some(TokenSource::Env(name.clone())),
                    variable,
                    keyring_problem: None,
                },
            };
        }
        let Some(account) = self.github_account() else {
            return ResolvedToken {
                token: None,
                status: TokenStatus {
                    variable,
                    ..TokenStatus::default()
                },
            };
        };
        match self.secrets().get(&account, prompt).await {
            Ok(token) => ResolvedToken {
                status: TokenStatus {
                    variable,
                    source: token.as_ref().map(|_| TokenSource::Keyring),
                    keyring_problem: None,
                },
                token,
            },
            Err(error) => {
                // Unavailable stores are normal (no desktop session, tests);
                // the reason is shown, never logged with any data.
                tracing::debug!("keyring not read");
                ResolvedToken {
                    token: None,
                    status: TokenStatus {
                        variable,
                        source: None,
                        keyring_problem: Some(error.to_string()),
                    },
                }
            }
        }
    }

    /// The client with the resolved token (none: public data, 60/h).
    pub async fn github_api(&self) -> GitHubApi {
        let token = self.github_token(false).await.token;
        GitHubApi::new(self.http().clone(), token.map(|t| t.expose().to_owned()))
    }

    /// Asks GitHub about `token` (or the one in use): `GET /rate_limit`,
    /// which costs no quota, and `GET /user` for the login. A rejected
    /// token is an error (`401`).
    pub async fn check_github_token(&self, token: Option<&Token>) -> Result<TokenCheck, AppError> {
        let resolved = if token.is_none() {
            self.github_token(false).await.token
        } else {
            None
        };
        let token = token.or(resolved.as_ref());
        let api = GitHubApi::new(self.http().clone(), token.map(|t| t.expose().to_owned()));
        let (core, search) = api.rate_limits().await?;
        let login = if token.is_some() {
            Some(api.whoami().await?.value)
        } else {
            None
        };
        Ok(TokenCheck {
            login,
            core,
            search,
        })
    }

    /// Stores `token` in the system keyring for the configured account.
    pub async fn store_github_token(&self, token: &Token) -> Result<String, AppError> {
        let account = self.require_account()?;
        self.secrets()
            .set(&account, token)
            .await
            .map_err(|e| AppError::Profile(e.to_string()))?;
        Ok(account)
    }

    /// Removes the stored token; `false` when there was none.
    pub async fn remove_github_token(&self) -> Result<bool, AppError> {
        let account = self.require_account()?;
        self.secrets()
            .remove(&account)
            .await
            .map_err(|e| AppError::Profile(e.to_string()))
    }

    fn require_account(&self) -> Result<String, AppError> {
        self.github_account().ok_or_else(|| {
            AppError::Profile(
                "set [github] username first: the keyring entry is stored per account".into(),
            )
        })
    }

    /// My Projects from SQLite: no network, whatever GitHub's state.
    pub async fn github_projects(&self) -> Result<ProjectsView, AppError> {
        let config = self.config();
        let now = Utc::now();
        let token = self.github_token(false).await.status;
        let Some(account) = self.github_account() else {
            return Ok(ProjectsView {
                token,
                now,
                ..ProjectsView::default()
            });
        };
        let projects = self
            .store()
            .github_projects_since(&account, growth_since(now))
            .await?;
        let exclusions = self.store().github_exclusions(&account).await?;
        let (analyzed, stack) = analysis_input(projects.clone(), &exclusions, now);
        let profile = TechProfile::build(&projects, &exclusions, now);
        let ctx = insights::Context {
            now,
            interests: config
                .profile
                .interests
                .iter()
                .flat_map(|i| std::iter::once(&i.name).chain(&i.keywords))
                .map(|k| k.to_lowercase())
                .collect(),
            local: self.local_matches(&stack, now).await?,
        };
        let recommendations = insights::recommend(&analyzed, &stack, &ctx);
        Ok(ProjectsView {
            sync: self.store().github_sync(&account).await?,
            account: Some(account),
            projects,
            stack,
            profile,
            exclusions,
            recommendations,
            token,
            include_private: config.github.include_private,
            now,
        })
    }

    /// Stored opportunities mentioning recurrent and new technologies,
    /// counted in one pass.
    async fn local_matches(
        &self,
        stack: &StackProfile,
        now: DateTime<Utc>,
    ) -> Result<Vec<insights::LocalMatches>, AppError> {
        let techs = insights::techs_to_match(stack);
        if techs.is_empty() {
            return Ok(Vec::new());
        }
        let query = |name: &str, kinds: &[sentri_core::Kind]| FeedQuery {
            text: Some(format!("tech:\"{name}\"")),
            kinds: kinds.to_vec(),
            sort: SortOrder::Newest,
            ..FeedQuery::view(FeedView::All)
        };
        let queries: Vec<FeedQuery> = techs
            .iter()
            .flat_map(|(_, name)| {
                [
                    query(name, &insights::LEARNING_KINDS),
                    query(name, &insights::COLLABORATION_KINDS),
                ]
            })
            .collect();
        let counts = self.store().count_each(&queries, now).await?;
        Ok(techs
            .into_iter()
            .zip(counts.chunks(2))
            .map(|((id, _), c)| insights::LocalMatches {
                tech: id,
                learning: c[0],
                collaboration: c[1],
            })
            .collect())
    }

    /// Whether an automatic sync should run now: configured, enabled, not
    /// backing off and older than `max_age`.
    pub async fn github_sync_due(&self, max_age: Duration) -> Result<bool, AppError> {
        let Some(account) = self.github_account() else {
            return Ok(false);
        };
        if !self.config().github.auto_sync {
            return Ok(false);
        }
        let now = Utc::now();
        let sync = self.store().github_sync(&account).await?;
        Ok(!sync.backing_off(now) && sync.listed_at.is_none_or(|t| now - t > max_age))
    }

    /// Syncs with the configured client. See [`Self::sync_github_with`].
    pub async fn sync_github(&self, mode: SyncMode) -> Result<SyncReport, AppError> {
        self.sync_github_with(&self.github_api().await, mode).await
    }

    /// Syncs My Projects through `api` (GitHub Enterprise or a test server).
    /// Errors are recorded with back-off; a rate limit is not retried before
    /// GitHub's reset time, even when asked by hand.
    pub async fn sync_github_with(
        &self,
        api: &GitHubApi,
        mode: SyncMode,
    ) -> Result<SyncReport, AppError> {
        let account = self
            .github_account()
            .ok_or_else(|| AppError::Profile("no [github] username configured".into()))?;
        let now = Utc::now();
        let state = self.store().github_sync(&account).await?;
        if state.rate_remaining == Some(0)
            && let Some(reset) = state.rate_reset_at.filter(|r| *r > now)
        {
            return Err(AppError::Http(FetchError::RateLimited {
                status: 403,
                retry_at: Some(reset),
            }));
        }
        match self.run_sync(api, &account, mode, now).await {
            Ok(report) => {
                let quota = report.rate_limit;
                let sync = GitHubSync {
                    account: account.clone(),
                    listed_at: Some(now),
                    analyzed_at: if mode == SyncMode::Full && report.pending == 0 {
                        Some(now)
                    } else {
                        state.analyzed_at
                    },
                    rate_limit: quota.map(|q| q.limit).or(state.rate_limit),
                    rate_remaining: quota.map(|q| q.remaining).or(state.rate_remaining),
                    rate_reset_at: quota.map(|q| q.reset).or(state.rate_reset_at),
                    ..GitHubSync::default()
                };
                self.store().save_github_sync(&sync).await?;
                self.refresh_profiles(&account).await;
                Ok(report)
            }
            Err(error) => {
                let retry = retry_at(&error);
                // The message may name the account; it stays in SQLite and
                // the status bar, not in logs.
                let mut failed = self
                    .store()
                    .record_github_failure(&account, &error.to_string(), retry, now)
                    .await?;
                if let Some(reset) = retry {
                    // Quota spent: not even a manual sync asks before reset.
                    failed.rate_remaining = Some(0);
                    failed.rate_reset_at = Some(reset);
                    self.store().save_github_sync(&failed).await?;
                }
                Err(error)
            }
        }
    }

    async fn run_sync(
        &self,
        api: &GitHubApi,
        account: &str,
        mode: SyncMode,
        now: DateTime<Utc>,
    ) -> Result<SyncReport, AppError> {
        let mut report = SyncReport::default();
        self.list_repositories(api, account, now, &mut report)
            .await?;
        if mode == SyncMode::Full {
            self.analyze_changed(api, account, now, &mut report).await?;
        }
        Ok(report)
    }

    async fn list_repositories(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        report: &mut SyncReport,
    ) -> Result<(), AppError> {
        let config = self.config();
        let visibility = if config.github.include_private && api.has_token() {
            Visibility::IncludePrivate
        } else {
            Visibility::Public
        };
        let stored = self
            .store()
            .github_projects_since(account, growth_since(now))
            .await?;
        let stored_listed = stored.iter().filter(|p| p.missing_since.is_none()).count();
        let mut ids: Vec<i64> = Vec::new();
        let mut complete = true;
        let mut listed = 0;
        for page in 1..=MAX_PAGES {
            let url = api.repos_url(account, visibility, page).to_string();
            let cached = self.store().github_validators(&url).await?;
            let validators = Validators {
                etag: cached.etag,
                last_modified: cached.last_modified,
            };
            match api.repos_page(account, visibility, page, &validators).await {
                Ok(answer) => {
                    note_quota(&mut report.rate_limit, &answer);
                    let count = answer.value.len();
                    listed += count;
                    ids.extend(answer.value.iter().map(|r| r.id));
                    self.store()
                        .save_github_repos(account, &answer.value, now)
                        .await?;
                    let fresh = HttpValidators {
                        etag: answer.validators.etag,
                        last_modified: answer.validators.last_modified,
                    };
                    self.store()
                        .save_github_validators(&url, &fresh, now)
                        .await?;
                    if count < PER_PAGE {
                        break;
                    }
                }
                Err(FetchError::NotModified) => {
                    // Unchanged page: what is stored for it is current.
                    complete = false;
                    let on_page = stored_listed
                        .saturating_sub((page - 1) * PER_PAGE)
                        .min(PER_PAGE);
                    listed += on_page;
                    if on_page < PER_PAGE {
                        break;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        report.listed = listed;
        report.not_modified = !complete && ids.is_empty();
        // Only a listing read entirely fresh can tell what disappeared.
        if complete {
            self.store()
                .mark_missing_github_repos(account, &ids, now)
                .await?;
        }
        Ok(())
    }

    async fn analyze_changed(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        report: &mut SyncReport,
    ) -> Result<(), AppError> {
        let projects = self
            .store()
            .github_projects_since(account, growth_since(now))
            .await?;
        let mut todo: Vec<&Project> = projects.iter().filter(|p| needs_analysis(p, now)).collect();
        todo.sort_by_key(|p| std::cmp::Reverse(p.repo.last_push()));
        for (done, project) in todo.iter().enumerate() {
            let budget = report.rate_limit.map(|q| q.remaining);
            if budget.is_some_and(|left| left - REQUESTS_PER_REPO < QUOTA_RESERVE) {
                report.pending = todo.len() - done;
                report.stopped = Some("stopped to keep API quota".into());
                return Ok(());
            }
            match self.analyze(api, project, now, report).await {
                Ok(analysis) => {
                    self.store()
                        .save_github_analysis(project.repo.id, &analysis, now)
                        .await?;
                    report.analyzed += 1;
                }
                Err(e @ FetchError::RateLimited { .. }) => {
                    report.pending = todo.len() - done;
                    return Err(e.into());
                }
                Err(e) => {
                    report.failed.push(format!("{}: {e}", project.repo.name));
                    report.pending += 1;
                }
            }
        }
        Ok(())
    }

    /// One repository: five API requests and a few raw manifests, in
    /// series.
    async fn analyze(
        &self,
        api: &GitHubApi,
        project: &Project,
        now: DateTime<Utc>,
        report: &mut SyncReport,
    ) -> Result<Analysis, FetchError> {
        let repo = &project.repo;
        let name = repo.full_name.as_str();
        let (paths, truncated) = match api.tree(name, &repo.default_branch).await {
            Ok(answer) => {
                note_quota(&mut report.rate_limit, &answer);
                answer.value
            }
            // An empty repository has no tree (409) or branch (404).
            Err(FetchError::Status(404 | 409)) => (Vec::new(), false),
            Err(e) => return Err(e),
        };
        let languages = api.languages(name).await?;
        note_quota(&mut report.rate_limit, &languages);
        let releases = api.releases(name).await?;
        note_quota(&mut report.rate_limit, &releases);
        let pulls = api.open_pulls(name).await?;
        note_quota(&mut report.rate_limit, &pulls);
        let weekly = match api.participation(name).await {
            Ok(answer) => {
                note_quota(&mut report.rate_limit, &answer);
                answer.value
            }
            Err(e @ FetchError::RateLimited { .. }) => return Err(e),
            // Statistics are optional; their absence is shown as unknown.
            Err(_) => None,
        };
        let mut manifests = Vec::new();
        for path in tech::manifests_to_fetch(&paths) {
            match api
                .raw_file(
                    name,
                    &repo.default_branch,
                    &path,
                    repo.private,
                    tech::MAX_MANIFEST_BYTES,
                )
                .await
            {
                Ok(Some(text)) => manifests.push((path, text)),
                Ok(None) => {}
                Err(e @ FetchError::RateLimited { .. }) => return Err(e),
                Err(error) => tracing::debug!(%error, "manifest skipped"),
            }
        }
        let technologies = tech::detect(tech::Contents {
            paths: &paths,
            manifests: &manifests,
            languages: &languages.value,
            topics: &repo.topics,
        });
        Ok(Analysis {
            analyzed_at: Some(now),
            pushed_at: repo.pushed_at,
            languages: languages.value,
            technologies,
            releases: releases.value,
            open_pulls: Some(pulls.value),
            weekly_commits: weekly,
            tree_truncated: truncated,
        })
    }

    /// Rebuilds what the feed matches from the stored repositories: the
    /// technology profile (SQLite) and the older signals cache. Failures
    /// only leave the previous profile in place.
    pub(crate) async fn refresh_profiles(&self, account: &str) {
        if let Err(error) = self.rebuild_profiles(account).await {
            tracing::debug!(%error, "could not rebuild the GitHub profile");
        }
    }

    async fn rebuild_profiles(&self, account: &str) -> Result<TechProfile, AppError> {
        let now = Utc::now();
        let projects = self
            .store()
            .github_projects_since(account, now.date_naive())
            .await?;
        let exclusions = self.store().github_exclusions(account).await?;
        let profile = TechProfile::build(&projects, &exclusions, now);
        self.store()
            .save_match_profile(account, &profile, now)
            .await?;
        let (analyzed, stack) = analysis_input(projects, &exclusions, now);
        self.save_github_signals(account, &GitHubSignals::from_projects(&analyzed, &stack));
        Ok(profile)
    }

    /// The technology profile the feed matches: the stored one, or built
    /// once from stored repositories (databases from before it existed).
    /// `None` without an account or repositories. Never uses the network.
    pub async fn match_profile(&self) -> Result<Option<TechProfile>, AppError> {
        let Some(account) = self.github_account() else {
            return Ok(None);
        };
        if let Some(profile) = self.store().match_profile(&account).await? {
            return Ok(Some(profile).filter(|p| !p.is_empty()));
        }
        if self.store().github_projects(&account).await?.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.rebuild_profiles(&account).await?).filter(|p| !p.is_empty()))
    }

    pub async fn github_exclusions(&self) -> Result<Exclusions, AppError> {
        let account = self.require_account()?;
        Ok(self.store().github_exclusions(&account).await?)
    }

    /// Leaves a repository or technology out of the analysis (or brings it
    /// back) and rebuilds the profile. Returns whether anything changed.
    pub async fn set_github_exclusion(
        &self,
        kind: ExclusionKind,
        key: &str,
        excluded: bool,
    ) -> Result<bool, AppError> {
        let account = self.require_account()?;
        let key = match kind {
            ExclusionKind::Repo => key.trim().to_owned(),
            ExclusionKind::Tech => sentri_core::github::matching::tech_key(key),
        };
        let changed = self
            .store()
            .set_github_exclusion(&account, kind, &key, excluded, Utc::now())
            .await?;
        if changed {
            self.rebuild_profiles(&account).await?;
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentri_core::github::Repo;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    #[test]
    fn analysis_is_repeated_only_when_needed() {
        let pushed = Some(now() - Duration::days(3));
        let mut p = Project {
            repo: Repo {
                pushed_at: pushed,
                ..Repo::default()
            },
            ..Project::default()
        };
        assert!(needs_analysis(&p, now()), "never analyzed");
        p.analysis = Some(Analysis {
            analyzed_at: Some(now() - Duration::days(1)),
            pushed_at: pushed,
            weekly_commits: Some(vec![1]),
            ..Analysis::default()
        });
        assert!(!needs_analysis(&p, now()), "current");
        p.repo.pushed_at = Some(now());
        assert!(needs_analysis(&p, now()), "new push");
        p.repo.pushed_at = pushed;
        p.analysis.as_mut().unwrap().analyzed_at = Some(now() - Duration::days(8));
        assert!(needs_analysis(&p, now()), "a week old");
        p.analysis.as_mut().unwrap().analyzed_at = Some(now() - Duration::hours(2));
        p.analysis.as_mut().unwrap().weekly_commits = None;
        assert!(needs_analysis(&p, now()), "statistics were still computing");
        p.repo.fork = true;
        assert!(!needs_analysis(&p, now()), "forks are not analyzed");
    }

    #[test]
    fn report_summary_reads_as_one_line() {
        let report = SyncReport {
            listed: 12,
            analyzed: 3,
            pending: 2,
            stopped: Some("stopped to keep API quota".into()),
            ..SyncReport::default()
        };
        assert_eq!(
            report.summary(),
            "12 repositories · 3 analyzed · 2 pending · stopped to keep API quota"
        );
    }
}
