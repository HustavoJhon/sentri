//! GitHub › Explore, Open Source and Contributions: synchronization, the offline
//! view and your local choices (follow, ignore, notes, saved issues).
//!
//! [`Sentri::open_source`] reads only SQLite. [`Sentri::sync_open_source`]
//! talks to GitHub with `GET` requests only, in three scopes with their own
//! frequency, back-off and quota:
//!
//! - **Explore** (every [`EXPLORE_REFRESH_HOURS`]): the weekly and monthly
//!   GitHub Trending lists, for every language and your main ones (raw
//!   files, no quota), then at most [`explore::MAX_QUERIES`] repository
//!   searches for projects like yours (search quota).
//! - **Projects** (every [`STARS_REFRESH_HOURS`] when the tab opens):
//!   public stars with conditional requests per page, then the activity of
//!   followed projects (daily) and other starred ones (weekly, or as soon
//!   as their last push changes) — [`REQUESTS_PER_ACTIVITY`] requests each,
//!   at most [`ACTIVITY_PER_SYNC`] projects per sync, while the shared
//!   core quota keeps its reserve.
//! - **Contributions** (every [`ISSUES_REFRESH_HOURS`]): at most
//!   [`contrib::MAX_QUERIES`] issue searches (search quota, counted
//!   apart), then saved issues refreshed one by one (daily) and metadata
//!   of the repositories found (core quota).
//!
//! Explore and Contributions share GitHub's search quota, which renews every
//! minute: when it is short they wait for it, at most
//! [`SEARCH_WAIT_SECONDS`] in all. A rate limit is never retried before GitHub's reset time, even with a
//! manual sync. Stars on GitHub are only read, never changed.

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, Utc};
use sentri_core::Opportunity;
use sentri_core::github::contrib::{self, Match, MatchProfile, Relation};
use sentri_core::github::explore::{self, Found, Period, Pick, Trend};
use sentri_core::github::oss::{self, OssContext, RECENT_DAYS};
use sentri_core::github::{Contribution, Mark, OssRepo, Recommendation, Repo, RepoActivity, Track};
use sentri_sources::github_api::{Answer, PER_PAGE};
use sentri_sources::{FetchError, GitHubApi, RateLimit, Validators};
use sentri_storage::{GitHubSync, HttpValidators, ResourceSync, resource};

use crate::github::{QUOTA_RESERVE, TokenStatus, note_quota, retry_at};
use crate::{AppError, Sentri};

/// The star list is read again after this many hours.
pub const STARS_REFRESH_HOURS: i64 = 12;
/// Issue search runs again after this many hours.
pub const ISSUES_REFRESH_HOURS: i64 = 6;
/// Trending and similar projects are read again after this many hours.
pub const EXPLORE_REFRESH_HOURS: i64 = 12;
/// Collecting reads the trending lists again after this many hours (they
/// are published once a day).
pub const TRENDS_REFRESH_HOURS: i64 = 6;
/// Stars gained "this week" are not shown from lists older than this.
pub const TRENDS_MAX_AGE_DAYS: i64 = 7;
/// How long a sync waits for the search quota, which renews every minute.
pub const SEARCH_WAIT_SECONDS: i64 = 65;
/// Followed projects: activity checked again after this many hours.
pub const FOLLOWED_ACTIVITY_HOURS: i64 = 24;
/// Other starred projects: after this many days (or a new push).
pub const STARRED_ACTIVITY_DAYS: i64 = 7;
/// Saved issues: refreshed one by one after this many hours.
pub const SAVED_REFRESH_HOURS: i64 = 24;
/// Repository metadata of issues found is refreshed after this many days.
pub const ENRICH_DAYS: i64 = 7;
/// Requests per activity check: releases, commit statistics, recent issues
/// and pull requests.
pub const REQUESTS_PER_ACTIVITY: i64 = 3;
/// Activity checks per sync; the rest waits for the next one.
pub const ACTIVITY_PER_SYNC: usize = 20;
/// Saved issues refreshed per sync.
pub const SAVED_PER_SYNC: usize = 20;
/// Repositories of found issues whose metadata is fetched per sync.
pub const ENRICH_PER_SYNC: usize = 15;
/// Star pages read at most (100 stars each).
pub const MAX_STAR_PAGES: usize = 10;
/// Releases read per project.
pub const RELEASES_PER_REPO: usize = 10;
/// Searches left untouched in the search quota.
pub const SEARCH_RESERVE: i64 = 1;
/// Issues shown: seen by searches up to this many days before the last
/// one (so the list survives offline weeks).
pub const ISSUE_WINDOW_DAYS: i64 = 14;
/// Cached issues you never marked are deleted after this many days unseen.
pub const ISSUE_RETENTION_DAYS: i64 = 30;

/// What a sync covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OssScope {
    /// GitHub Trending and projects similar to yours.
    Explore,
    /// Stars and project activity.
    Projects,
    /// Issue search, saved issues and repository metadata.
    Contributions,
}

impl OssScope {
    pub const fn resource(self) -> &'static str {
        match self {
            Self::Explore => resource::EXPLORE,
            Self::Projects => resource::STARS,
            Self::Contributions => resource::ISSUES,
        }
    }

    pub const fn refresh_hours(self) -> i64 {
        match self {
            Self::Explore => EXPLORE_REFRESH_HOURS,
            Self::Projects => STARS_REFRESH_HOURS,
            Self::Contributions => ISSUES_REFRESH_HOURS,
        }
    }
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OssSyncReport {
    /// Projects of the trending lists, and found by similarity searches.
    pub trending: usize,
    pub similar_found: usize,
    pub starred: usize,
    /// GitHub confirmed the star list had not changed.
    pub stars_unchanged: bool,
    pub unstarred: u64,
    pub activity_checked: usize,
    /// Projects still waiting for an activity check.
    pub activity_pending: usize,
    pub searches: usize,
    pub issues_found: usize,
    /// GitHub said some search stopped early.
    pub incomplete: bool,
    pub saved_refreshed: usize,
    pub enriched: usize,
    pub pruned: u64,
    pub failed: Vec<String>,
    /// Why the sync stopped early (quota, no profile).
    pub stopped: Option<String>,
    pub core: Option<RateLimit>,
    pub search: Option<RateLimit>,
    /// The search quota ran out; searches wait until then.
    pub search_reset: Option<DateTime<Utc>>,
}

impl OssSyncReport {
    /// One line for the status bar.
    pub fn summary(&self, scope: OssScope) -> String {
        let mut parts = Vec::new();
        match scope {
            OssScope::Explore => parts.push(format!(
                "{} trending · {} found in {} searches",
                self.trending, self.similar_found, self.searches
            )),
            OssScope::Projects => {
                parts.push(if self.stars_unchanged {
                    format!("{} starred, unchanged", self.starred)
                } else {
                    format!("{} starred", self.starred)
                });
                if self.activity_checked > 0 {
                    parts.push(format!("{} checked", self.activity_checked));
                }
                if self.activity_pending > 0 {
                    parts.push(format!("{} pending", self.activity_pending));
                }
            }
            OssScope::Contributions => {
                parts.push(format!(
                    "{} issues from {} searches",
                    self.issues_found, self.searches
                ));
                if self.incomplete {
                    parts.push("some searches incomplete".into());
                }
                if self.saved_refreshed > 0 {
                    parts.push(format!("{} saved refreshed", self.saved_refreshed));
                }
            }
        }
        if !self.failed.is_empty() {
            parts.push(format!("{} failed", self.failed.len()));
        }
        if let Some(reason) = &self.stopped {
            parts.push(reason.clone());
        }
        if let Some(q) = self.core {
            parts.push(format!("quota {}/{}", q.remaining, q.limit));
        }
        if let Some(q) = self.search {
            parts.push(format!("search {}/{}", q.remaining, q.limit));
        }
        parts.join(" · ")
    }
}

/// An opportunity and why it fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scored {
    pub contribution: Contribution,
    pub score: Match,
}

/// Everything the Open Source and Contributions tabs show, from SQLite.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpenSourceView {
    pub account: Option<String>,
    /// Starred (still) or tracked projects.
    pub repos: Vec<OssRepo>,
    /// Open issues found recently plus everything you marked, scored.
    pub contributions: Vec<Scored>,
    pub suggestions: Vec<Recommendation>,
    /// Explore: trending projects and projects like yours, scored.
    pub picks: Vec<Pick>,
    pub explore_sync: ResourceSync,
    /// What the scores compare against (from My Projects).
    pub profile: MatchProfile,
    /// Your relation to each listed project, by lowercase `owner/name`.
    pub relations: HashMap<String, Relation>,
    pub stars_sync: ResourceSync,
    pub issues_sync: ResourceSync,
    /// Core quota and My Projects sync state (shared).
    pub core: GitHubSync,
    pub token: TokenStatus,
    pub now: DateTime<Utc>,
}

impl OpenSourceView {
    pub fn repo(&self, id: i64) -> Option<&OssRepo> {
        self.repos.iter().find(|r| r.repo.id == id)
    }

    /// Your relation to a repository (`owner/name`, any case).
    pub fn relation(&self, name: &str) -> Relation {
        self.relations
            .get(&name.to_lowercase())
            .copied()
            .unwrap_or_default()
    }

    /// An issue by GitHub id or `owner/name#number`.
    pub fn issue(&self, reference: &str) -> Option<&Scored> {
        let reference = reference.trim();
        if let Ok(id) = reference.parse::<i64>() {
            return self
                .contributions
                .iter()
                .find(|s| s.contribution.issue.id == id);
        }
        let (repo, number) = reference.rsplit_once('#')?;
        let number: u64 = number.parse().ok()?;
        self.contributions.iter().find(|s| {
            s.contribution.issue.number == number
                && s.contribution.issue.repo.eq_ignore_ascii_case(repo)
        })
    }
}

/// The core quota during one sync: what GitHub last said, when still valid.
struct Quota {
    last: Option<RateLimit>,
}

impl Quota {
    fn allows(&self, cost: i64) -> bool {
        self.last
            .is_none_or(|q| q.remaining - cost >= QUOTA_RESERVE)
    }

    fn note<T>(&mut self, answer: &Answer<T>) {
        note_quota(&mut self.last, answer);
    }
}

fn validators(cached: HttpValidators) -> Validators {
    Validators {
        etag: cached.etag,
        last_modified: cached.last_modified,
    }
}

fn fresh(answer: &Validators) -> HttpValidators {
    HttpValidators {
        etag: answer.etag.clone(),
        last_modified: answer.last_modified.clone(),
    }
}

/// Whether a project's activity should be checked now.
fn activity_due(r: &OssRepo, now: DateTime<Utc>) -> bool {
    if r.ignored() {
        return false;
    }
    let Some(activity) = &r.activity else {
        return true;
    };
    if r.repo.archived {
        // Archived projects no longer change.
        return false;
    }
    let age = activity.checked_at.map_or(Duration::MAX, |t| now - t);
    if r.following() {
        age > Duration::hours(FOLLOWED_ACTIVITY_HOURS) || r.activity_stale()
    } else {
        age > Duration::days(STARRED_ACTIVITY_DAYS) || r.activity_stale()
    }
}

impl Sentri {
    /// Open Source and Contributions from SQLite: no network.
    pub async fn open_source(&self) -> Result<OpenSourceView, AppError> {
        let now = Utc::now();
        let token = self.github_token(false).await.status;
        let Some(account) = self.github_account() else {
            return Ok(OpenSourceView {
                token,
                now,
                ..OpenSourceView::default()
            });
        };
        let store = self.store();
        let exclusions = store.github_exclusions(&account).await?;
        let (projects, stack) =
            crate::github::analysis_input(store.github_projects(&account).await?, &exclusions, now);
        let profile = MatchProfile::build(&stack, &projects);
        let repos = store.oss_repos(&account).await?;
        let issues_sync = store.github_resource(&account, resource::ISSUES).await?;
        let since = issues_sync.synced_at.unwrap_or(now) - Duration::days(ISSUE_WINDOW_DAYS);
        let own = format!("{account}/");
        let contributions: Vec<Contribution> = store
            .github_contributions(since)
            .await?
            .into_iter()
            .filter(|c| !c.issue.repo.to_ascii_lowercase().starts_with(&own))
            .collect();
        let relations = relations(&repos);
        let scored = score_all(&contributions, &relations, &profile, now);
        let open: Vec<Contribution> = contributions
            .iter()
            .filter(|c| contrib::listable(c) && !c.dismissed() && c.issue.assignees == 0)
            .cloned()
            .collect();
        let known: BTreeSet<i64> = repos.iter().map(|r| r.repo.id).collect();
        let mut discovered: Vec<Repo> = Vec::new();
        for c in &open {
            if let Some(repo) = c.repo.as_ref().filter(|r| !known.contains(&r.id))
                && !discovered.iter().any(|d| d.id == repo.id)
            {
                discovered.push(repo.clone());
            }
        }
        let suggestions = oss::suggest(
            &repos,
            &OssContext {
                now,
                profile: &profile,
                contributions: &open,
                discovered: &discovered,
            },
        );
        let picks = explore::picks(&explore::Inputs {
            account: &account,
            trends: &store.github_trends(&account).await?,
            found: &store.github_found(&account).await?,
            known: &repos,
            projects: &projects,
            profile: &profile,
            interests: &self.config().profile.interests,
            now,
        });
        Ok(OpenSourceView {
            picks,
            explore_sync: store.github_resource(&account, resource::EXPLORE).await?,
            stars_sync: store.github_resource(&account, resource::STARS).await?,
            core: store.github_sync(&account).await?,
            account: Some(account),
            repos,
            contributions: scored,
            suggestions,
            profile,
            relations,
            issues_sync,
            token,
            now,
        })
    }

    /// Hours between automatic syncs of `scope`: its own minimum, or more if
    /// `github.auto_sync_hours` asks for it.
    fn refresh_hours(&self, scope: OssScope) -> i64 {
        scope
            .refresh_hours()
            .max(i64::from(self.config().github.auto_sync_hours))
    }

    /// Whether an automatic sync of `scope` should run now.
    pub async fn open_source_due(&self, scope: OssScope) -> Result<bool, AppError> {
        let Some(account) = self.github_account() else {
            return Ok(false);
        };
        if !self.config().github.auto_sync {
            return Ok(false);
        }
        let now = Utc::now();
        let sync = self
            .store()
            .github_resource(&account, scope.resource())
            .await?;
        Ok(!sync.backing_off(now)
            && sync.exhausted_until(now).is_none()
            && sync
                .synced_at
                .is_none_or(|t| now - t > Duration::hours(self.refresh_hours(scope))))
    }

    /// Syncs `scope` with the configured client.
    pub async fn sync_open_source(&self, scope: OssScope) -> Result<OssSyncReport, AppError> {
        self.sync_open_source_with(&self.github_api().await, scope)
            .await
    }

    /// Syncs `scope` through `api`. Failures back off; a spent quota (core
    /// or search) refuses to start until GitHub's reset time.
    pub async fn sync_open_source_with(
        &self,
        api: &GitHubApi,
        scope: OssScope,
    ) -> Result<OssSyncReport, AppError> {
        let account = self
            .github_account()
            .ok_or_else(|| AppError::Profile("no [github] username configured".into()))?;
        let now = Utc::now();
        let core = self.store().github_sync(&account).await?;
        let core_reset = core.rate_reset_at.filter(|r| *r > now);
        if core.rate_remaining == Some(0)
            && let Some(reset) = core_reset
        {
            return Err(rate_limited(reset));
        }
        let state = self
            .store()
            .github_resource(&account, scope.resource())
            .await?;
        if let Some(reset) = state.exhausted_until(now) {
            return Err(rate_limited(reset));
        }
        let mut quota = Quota {
            last: core_reset.and_then(|reset| {
                Some(RateLimit {
                    limit: core.rate_limit?,
                    remaining: core.rate_remaining?,
                    reset,
                    resource: sentri_sources::QuotaResource::Core,
                })
            }),
        };
        let mut report = OssSyncReport::default();
        if scope != OssScope::Projects {
            report.search = self.search_quota(&account, now).await?;
        }
        let result = match scope {
            OssScope::Explore => self.sync_explore(api, &account, now, &mut report).await,
            OssScope::Projects => {
                self.sync_projects(api, &account, now, &mut quota, &mut report)
                    .await
            }
            OssScope::Contributions => {
                self.sync_contributions(api, &account, now, &mut quota, &mut report)
                    .await
            }
        };
        report.core = quota.last;
        self.save_core_quota(&account, quota.last).await?;
        match result {
            Ok(()) => {
                let mut done = ResourceSync {
                    account: account.clone(),
                    resource: scope.resource().to_owned(),
                    synced_at: Some(now),
                    ..ResourceSync::default()
                };
                if let Some(q) = report.search {
                    done.rate_limit = Some(q.limit);
                    done.rate_remaining = Some(q.remaining);
                    done.rate_reset_at = Some(q.reset);
                }
                self.store().save_github_resource(&done).await?;
                if scope == OssScope::Projects && report.activity_pending == 0 {
                    let activity = ResourceSync {
                        account: account.clone(),
                        resource: resource::ACTIVITY.into(),
                        synced_at: Some(now),
                        ..ResourceSync::default()
                    };
                    self.store().save_github_resource(&activity).await?;
                }
                Ok(report)
            }
            Err(error) => {
                self.record_oss_failure(&account, scope, &error, report.search_reset, now)
                    .await?;
                Err(error)
            }
        }
    }

    async fn record_oss_failure(
        &self,
        account: &str,
        scope: OssScope,
        error: &AppError,
        search_reset: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let retry = retry_at(error);
        let mut failed = self
            .store()
            .record_github_resource_failure(
                account,
                scope.resource(),
                &error.to_string(),
                retry,
                now,
            )
            .await?;
        let Some(reset) = retry else { return Ok(()) };
        if search_reset.is_some() {
            failed.rate_remaining = Some(0);
            failed.rate_reset_at = Some(reset);
            self.store().save_github_resource(&failed).await?;
        } else {
            let mut core = self.store().github_sync(account).await?;
            core.rate_remaining = Some(0);
            core.rate_reset_at = Some(reset);
            self.store().save_github_sync(&core).await?;
        }
        Ok(())
    }

    /// Writes the last core quota seen into the shared My Projects state.
    async fn save_core_quota(
        &self,
        account: &str,
        quota: Option<RateLimit>,
    ) -> Result<(), AppError> {
        let Some(q) = quota else { return Ok(()) };
        let mut sync = self.store().github_sync(account).await?;
        sync.rate_limit = Some(q.limit);
        sync.rate_remaining = Some(q.remaining);
        sync.rate_reset_at = Some(q.reset);
        self.store().save_github_sync(&sync).await?;
        Ok(())
    }

    /// The search quota last seen by any scope, while still valid.
    async fn search_quota(
        &self,
        account: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimit>, AppError> {
        let mut last: Option<RateLimit> = None;
        for resource in [resource::EXPLORE, resource::ISSUES] {
            let sync = self.store().github_resource(account, resource).await?;
            let (Some(limit), Some(remaining), Some(reset)) =
                (sync.rate_limit, sync.rate_remaining, sync.rate_reset_at)
            else {
                continue;
            };
            let quota = RateLimit {
                limit,
                remaining,
                reset,
                resource: sentri_sources::QuotaResource::Search,
            };
            if reset > now && last.is_none_or(|l| (reset, -remaining) > (l.reset, -l.remaining)) {
                last = Some(quota);
            }
        }
        Ok(last)
    }

    async fn sync_explore(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let exclusions = self.store().github_exclusions(account).await?;
        let (projects, stack) = crate::github::analysis_input(
            self.store().github_projects(account).await?,
            &exclusions,
            now,
        );
        let profile = MatchProfile::build(&stack, &projects);
        let trending = self
            .sync_trending(api, account, &profile, now, report)
            .await;
        // A problem with one source does not stop the other.
        self.sync_similar(api, account, &explore::seeds(&projects, now), now, report)
            .await?;
        trending?;
        self.share_trending(account, now).await
    }

    /// The lists of every language decide the result; the ones of your main
    /// languages add to them.
    async fn sync_trending(
        &self,
        api: &GitHubApi,
        account: &str,
        profile: &MatchProfile,
        now: DateTime<Utc>,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let mut trends: Vec<Trend> = Vec::new();
        for period in Period::ALL {
            trends.extend(api.trending(period, None, now).await?);
            for language in profile.search_languages() {
                match api.trending(period, Some(language), now).await {
                    Ok(list) => trends.extend(list),
                    Err(e) => report
                        .failed
                        .push(format!("trending {language} {}: {e}", period.label())),
                }
            }
        }
        report.trending = trends
            .iter()
            .map(|t| t.repo.full_name.to_lowercase())
            .collect::<BTreeSet<_>>()
            .len();
        Ok(self
            .store()
            .save_github_trends(account, &trends, now)
            .await?)
    }

    /// The opportunities of a trending source: this week's list as Explore
    /// shows it, read again when it is old. Both sections thus agree.
    pub(crate) async fn collect_trending(
        &self,
        source: &str,
        max_items: usize,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, AppError> {
        let account = self.github_account().unwrap_or_default();
        let fresh = self
            .store()
            .github_trends_at(&account)
            .await?
            .is_some_and(|t| now - t < Duration::hours(TRENDS_REFRESH_HOURS));
        if !fresh {
            let exclusions = self.store().github_exclusions(&account).await?;
            let (projects, stack) = crate::github::analysis_input(
                self.store().github_projects(&account).await?,
                &exclusions,
                now,
            );
            let profile = MatchProfile::build(&stack, &projects);
            let mut report = OssSyncReport::default();
            self.sync_trending(
                &self.github_api().await,
                &account,
                &profile,
                now,
                &mut report,
            )
            .await?;
        }
        self.week_opportunities(&account, source, max_items, now)
            .await
    }

    /// This week's trending projects as opportunities, most stars gained
    /// first.
    async fn week_opportunities(
        &self,
        account: &str,
        source: &str,
        max_items: usize,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, AppError> {
        let mut week: Vec<Trend> = self.store().github_trends(account).await?;
        week.retain(|t| t.period == Period::Week);
        week.sort_by_key(|t| std::cmp::Reverse(t.gained));
        let mut seen = BTreeSet::new();
        Ok(week
            .iter()
            .filter(|t| seen.insert(t.repo.full_name.to_lowercase()))
            .filter_map(|t| sentri_sources::github::trend(t, source, now))
            .take(max_items)
            .collect())
    }

    /// After an Explore sync, the Open Source view gets the same projects.
    async fn share_trending(&self, account: &str, now: DateTime<Utc>) -> Result<(), AppError> {
        let config = self.config();
        let sources = config
            .sources
            .iter()
            .filter(|s| s.enabled && crate::collect::follows_week(s));
        for source in sources {
            for item in self
                .week_opportunities(account, &source.name, source.max_items, now)
                .await?
            {
                self.store().upsert_opportunity(&item).await?;
            }
        }
        Ok(())
    }

    /// Stars gained this week by project URL; empty when the lists are old.
    pub(crate) async fn week_stars(&self) -> Result<crate::ranking::WeekStars, AppError> {
        let account = self.github_account().unwrap_or_default();
        let current = self
            .store()
            .github_trends_at(&account)
            .await?
            .is_some_and(|t| Utc::now() - t <= Duration::days(TRENDS_MAX_AGE_DAYS));
        let mut week = crate::ranking::WeekStars::new();
        if current {
            for t in self.store().github_trends(&account).await? {
                if t.period == Period::Week {
                    let gained = week.entry(t.repo.html_url.to_lowercase()).or_default();
                    *gained = t.gained.max(*gained);
                }
            }
        }
        Ok(week)
    }

    async fn sync_similar(
        &self,
        api: &GitHubApi,
        account: &str,
        seeds: &[explore::Seed],
        now: DateTime<Utc>,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let queries = explore::plan(seeds, now);
        if queries.is_empty() {
            report.stopped =
                Some("nothing to compare yet: sync My Projects to find similar ones".into());
            return Ok(());
        }
        let mut found: Vec<Found> = Vec::new();
        let mut limited = None;
        let mut waited = false;
        for query in &queries {
            if !search_allowed(report, &mut waited).await {
                break;
            }
            match api.search_repos(query, explore::RESULTS_PER_QUERY).await {
                Ok(answer) => {
                    if answer.rate_limit.is_some() {
                        report.search = answer.rate_limit;
                    }
                    report.searches += 1;
                    found.extend(
                        answer
                            .value
                            .into_iter()
                            .map(|repo| Found { repo, seen_at: now }),
                    );
                }
                Err(FetchError::RateLimited { status, retry_at }) => {
                    let reset = retry_at.unwrap_or(now + Duration::minutes(1));
                    report.search_reset = Some(reset);
                    limited = Some(FetchError::RateLimited {
                        status,
                        retry_at: Some(reset),
                    });
                    break;
                }
                Err(e) => report.failed.push(format!("search: {e}")),
            }
        }
        let mut seen = BTreeSet::new();
        found.retain(|f| seen.insert(f.repo.id));
        report.similar_found = found.len();
        // Searches that did not run this time keep their last results.
        found.extend(
            self.store()
                .github_found(account)
                .await?
                .into_iter()
                .filter(|f| now - f.seen_at <= Duration::days(explore::FOUND_DAYS))
                .filter(|f| seen.insert(f.repo.id)),
        );
        self.store().save_github_found(account, &found, now).await?;
        limited.map_or(Ok(()), |e| Err(e.into()))
    }

    async fn sync_projects(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        self.list_stars(api, account, now, quota, report).await?;
        self.check_activity(api, account, now, quota, report).await
    }

    async fn list_stars(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let stored = self
            .store()
            .oss_repos(account)
            .await?
            .iter()
            .filter(|r| r.starred)
            .count();
        let mut ids = Vec::new();
        let mut complete = true;
        let mut listed = 0;
        for page in 1..=MAX_STAR_PAGES {
            if !quota.allows(1) {
                complete = false;
                report.stopped = Some("stopped to keep API quota".into());
                break;
            }
            let url = api.starred_url(account, page).to_string();
            let cached = validators(self.store().github_validators(&url).await?);
            match api.starred_page(account, page, &cached).await {
                Ok(answer) => {
                    quota.note(&answer);
                    // Own and private repositories are dropped from the
                    // page; GitHub's own page size tells the end.
                    let last = answer.value.listed < PER_PAGE;
                    let stars: Vec<(Repo, Option<DateTime<Utc>>)> = answer
                        .value
                        .stars
                        .into_iter()
                        .map(|s| (s.repo, s.starred_at))
                        .collect();
                    listed += stars.len();
                    ids.extend(stars.iter().map(|(r, _)| r.id));
                    self.store().save_github_stars(account, &stars, now).await?;
                    self.store()
                        .save_github_validators(&url, &fresh(&answer.validators), now)
                        .await?;
                    if last {
                        break;
                    }
                }
                Err(FetchError::NotModified) => {
                    complete = false;
                    let on_page = stored.saturating_sub((page - 1) * PER_PAGE).min(PER_PAGE);
                    listed += on_page;
                    if on_page < PER_PAGE {
                        break;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        report.starred = listed;
        report.stars_unchanged = !complete && ids.is_empty();
        if complete {
            report.unstarred = self.store().mark_unstarred(account, &ids, now).await?;
        }
        Ok(())
    }

    async fn check_activity(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let repos = self.store().oss_repos(account).await?;
        let mut todo: Vec<&OssRepo> = repos.iter().filter(|r| activity_due(r, now)).collect();
        // Followed first, then the most recently pushed.
        todo.sort_by_key(|r| (!r.following(), std::cmp::Reverse(r.repo.pushed_at)));
        for (done, r) in todo.iter().enumerate() {
            let refresh_meta = r.following() && !r.starred;
            let cost = REQUESTS_PER_ACTIVITY + i64::from(refresh_meta);
            if done >= ACTIVITY_PER_SYNC || !quota.allows(cost) {
                report.activity_pending = todo.len() - done;
                if done < ACTIVITY_PER_SYNC {
                    report.stopped = Some("stopped to keep API quota".into());
                }
                return Ok(());
            }
            let mut repo = r.repo.clone();
            if refresh_meta {
                // Followed but not starred: the star list does not refresh it.
                match self.refresh_repo(api, &repo.full_name, now, quota).await {
                    Ok(Some(fresh)) => repo = fresh,
                    Ok(None) => {}
                    Err(e @ FetchError::RateLimited { .. }) => {
                        report.activity_pending = todo.len() - done;
                        return Err(e.into());
                    }
                    Err(e) => report.failed.push(format!("{}: {e}", repo.full_name)),
                }
            }
            match self.repo_activity(api, &repo, now, quota).await {
                Ok(activity) => {
                    self.store()
                        .save_oss_activity(repo.id, &activity, now)
                        .await?;
                    report.activity_checked += 1;
                }
                Err(e @ FetchError::RateLimited { .. }) => {
                    report.activity_pending = todo.len() - done;
                    return Err(e.into());
                }
                Err(e) => {
                    report.failed.push(format!("{}: {e}", repo.full_name));
                    report.activity_pending += 1;
                }
            }
        }
        Ok(())
    }

    /// One repository's metadata with a conditional request; `None` when
    /// unchanged.
    async fn refresh_repo(
        &self,
        api: &GitHubApi,
        name: &str,
        now: DateTime<Utc>,
        quota: &mut Quota,
    ) -> Result<Option<Repo>, FetchError> {
        let url = api.repo_url(name).to_string();
        let cached = self
            .store()
            .github_validators(&url)
            .await
            .map(validators)
            .unwrap_or_default();
        match api.repo(name, &cached).await {
            Ok(answer) => {
                quota.note(&answer);
                if self.store().save_oss_repo(&answer.value, now).await.is_ok() {
                    let _ = self
                        .store()
                        .save_github_validators(&url, &fresh(&answer.validators), now)
                        .await;
                }
                Ok(Some(answer.value))
            }
            Err(FetchError::NotModified) => {
                // Unchanged, but counts as checked.
                if let Ok(mut stored) = self.store().oss_repos_named(&[name.to_owned()]).await
                    && let Some(repo) = stored.pop()
                {
                    let _ = self.store().save_oss_repo(&repo, now).await;
                }
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Releases, commit statistics and recent issues and pull requests.
    async fn repo_activity(
        &self,
        api: &GitHubApi,
        repo: &Repo,
        now: DateTime<Utc>,
        quota: &mut Quota,
    ) -> Result<RepoActivity, FetchError> {
        let name = repo.full_name.as_str();
        let releases = api.latest_releases(name, RELEASES_PER_REPO).await?;
        quota.note(&releases);
        let weekly = match api.participation(name).await {
            Ok(answer) => {
                quota.note(&answer);
                answer.value
            }
            Err(e @ FetchError::RateLimited { .. }) => return Err(e),
            // Statistics may still be computing (202) or missing.
            Err(_) => None,
        };
        let recent = match api.recent_activity(name, RECENT_DAYS, now).await {
            Ok(answer) => {
                quota.note(&answer);
                Some(answer.value)
            }
            Err(e @ FetchError::RateLimited { .. }) => return Err(e),
            // Issues disabled (410) or similar: unknown, not zero.
            Err(_) => None,
        };
        Ok(RepoActivity {
            checked_at: Some(now),
            pushed_at: repo.pushed_at,
            releases: releases.value,
            weekly_commits: weekly,
            recent,
        })
    }

    async fn sync_contributions(
        &self,
        api: &GitHubApi,
        account: &str,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let exclusions = self.store().github_exclusions(account).await?;
        let (projects, stack) = crate::github::analysis_input(
            self.store().github_projects(account).await?,
            &exclusions,
            now,
        );
        let profile = MatchProfile::build(&stack, &projects);
        let repos = self.store().oss_repos(account).await?;
        let queries = contrib::plan(&profile, &contrib::search_repos(&repos, now));
        if queries.is_empty() {
            report.stopped =
                Some("nothing to search yet: sync My Projects or star projects".into());
        }
        let mut waited = false;
        for query in &queries {
            if !search_allowed(report, &mut waited).await {
                break;
            }
            // Search results change with every update: no validators, the
            // interval protects the quota instead.
            match api
                .search_issues(&query.q, contrib::RESULTS_PER_QUERY, &Validators::default())
                .await
            {
                Ok(answer) => {
                    if answer.rate_limit.is_some() {
                        report.search = answer.rate_limit;
                    }
                    report.searches += 1;
                    report.incomplete |= answer.value.incomplete;
                    report.issues_found += answer.value.issues.len();
                    let found: Vec<_> = answer
                        .value
                        .issues
                        .into_iter()
                        .map(|i| (i, query.language.clone()))
                        .collect();
                    self.store().save_github_issues(&found, now).await?;
                }
                Err(FetchError::RateLimited { status, retry_at }) => {
                    // Only searches wait: the core quota is untouched.
                    let reset = retry_at.unwrap_or(now + Duration::minutes(1));
                    report.search_reset = Some(reset);
                    return Err(FetchError::RateLimited {
                        status,
                        retry_at: Some(reset),
                    }
                    .into());
                }
                // A query GitHub rejects (422) does not stop the others.
                Err(e) => report.failed.push(format!("search: {e}")),
            }
        }
        self.refresh_saved(api, now, quota, report).await?;
        self.enrich_repos(api, now, quota, report).await?;
        report.pruned = self
            .store()
            .prune_github_issues(now - Duration::days(ISSUE_RETENTION_DAYS))
            .await?;
        Ok(())
    }

    /// Saved issues: state and assignment change; one request each.
    async fn refresh_saved(
        &self,
        api: &GitHubApi,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let saved: Vec<Contribution> = self
            .store()
            .github_contributions(now - Duration::days(ISSUE_RETENTION_DAYS))
            .await?
            .into_iter()
            .filter(|c| c.saved() && c.issue.open)
            .filter(|c| {
                c.last_seen_at
                    .is_none_or(|t| now - t > Duration::hours(SAVED_REFRESH_HOURS))
            })
            .take(SAVED_PER_SYNC)
            .collect();
        for c in saved {
            if !quota.allows(1) {
                report.stopped = Some("stopped to keep API quota".into());
                return Ok(());
            }
            match api
                .issue(&c.issue.repo, c.issue.number, &Validators::default())
                .await
            {
                Ok(answer) => {
                    quota.note(&answer);
                    if let Some(issue) = answer.value {
                        self.store().update_github_issue(&issue, now).await?;
                        report.saved_refreshed += 1;
                    }
                }
                Err(FetchError::Status(404 | 410)) => {
                    // Deleted or moved: kept, shown as closed.
                    let mut gone = c.issue.clone();
                    gone.open = false;
                    self.store().update_github_issue(&gone, now).await?;
                }
                Err(e @ FetchError::RateLimited { .. }) => return Err(e.into()),
                Err(e) => report
                    .failed
                    .push(format!("{}#{}: {e}", c.issue.repo, c.issue.number)),
            }
        }
        Ok(())
    }

    /// Metadata (language, topics, activity) of repositories found by
    /// search, for scoring and suggestions.
    async fn enrich_repos(
        &self,
        api: &GitHubApi,
        now: DateTime<Utc>,
        quota: &mut Quota,
        report: &mut OssSyncReport,
    ) -> Result<(), AppError> {
        let fetched = self.store().oss_repo_fetched().await?;
        let mut wanted: Vec<String> = Vec::new();
        for c in self
            .store()
            .github_contributions(now - Duration::days(ISSUE_WINDOW_DAYS))
            .await?
        {
            let name = c.issue.repo.to_lowercase();
            let current = fetched
                .get(&name)
                .is_some_and(|t| now - *t < Duration::days(ENRICH_DAYS));
            if !current && !c.dismissed() && !wanted.contains(&name) {
                wanted.push(name);
            }
        }
        for name in wanted.into_iter().take(ENRICH_PER_SYNC) {
            if !quota.allows(1) {
                report.stopped = Some("stopped to keep API quota".into());
                return Ok(());
            }
            match self.refresh_repo(api, &name, now, quota).await {
                Ok(_) => report.enriched += 1,
                Err(e @ FetchError::RateLimited { .. }) => return Err(e.into()),
                Err(e) => report.failed.push(format!("{name}: {e}")),
            }
        }
        Ok(())
    }

    /// A repository by `owner/name`: stored, or read once from GitHub.
    pub async fn find_oss_repo(&self, name: &str) -> Result<Repo, AppError> {
        let name = name.trim().trim_start_matches("https://github.com/");
        let name = name.trim_end_matches('/');
        let valid = name.split('/').count() == 2
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
        if !valid {
            return Err(AppError::Profile(format!(
                "{name:?} is not an owner/name repository"
            )));
        }
        if let Some(repo) = self
            .store()
            .oss_repos_named(&[name.to_owned()])
            .await?
            .pop()
        {
            return Ok(repo);
        }
        let answer = self
            .github_api()
            .await
            .repo(name, &Validators::default())
            .await?;
        if answer.value.private {
            return Err(AppError::Profile(
                "private repositories are not tracked".into(),
            ));
        }
        self.store()
            .save_oss_repo(&answer.value, Utc::now())
            .await?;
        Ok(answer.value)
    }

    /// Follows, ignores or clears a project, only in SENTRI. A trending
    /// project (without id) is looked up on GitHub first.
    pub async fn track_repo(&self, repo: &Repo, track: Option<Track>) -> Result<(), AppError> {
        let now = Utc::now();
        let looked_up;
        let repo = if repo.id == 0 {
            looked_up = self.find_oss_repo(&repo.full_name).await?;
            &looked_up
        } else {
            repo
        };
        self.store().save_oss_repo_if_missing(repo, now).await?;
        Ok(self.store().set_github_tracking(repo, track, now).await?)
    }

    pub async fn note_repo(&self, repo: &Repo, note: Option<&str>) -> Result<(), AppError> {
        let now = Utc::now();
        self.store().save_oss_repo_if_missing(repo, now).await?;
        Ok(self.store().set_github_repo_note(repo, note, now).await?)
    }

    pub async fn mark_issue(&self, issue_id: i64, mark: Option<Mark>) -> Result<(), AppError> {
        Ok(self
            .store()
            .set_github_issue_mark(issue_id, mark, Utc::now())
            .await?)
    }

    pub async fn note_issue(&self, issue_id: i64, note: Option<&str>) -> Result<(), AppError> {
        Ok(self
            .store()
            .set_github_issue_note(issue_id, note, Utc::now())
            .await?)
    }
}

/// Whether another search fits in the quota, waiting once for the next
/// minute when it is about to renew.
async fn search_allowed(report: &mut OssSyncReport, waited: &mut bool) -> bool {
    let Some(quota) = report.search.filter(|q| q.remaining <= SEARCH_RESERVE) else {
        return true;
    };
    let wait = quota.reset - Utc::now() + Duration::seconds(1);
    if *waited || wait > Duration::seconds(SEARCH_WAIT_SECONDS) {
        report.stopped = Some("stopped to keep search quota".into());
        return false;
    }
    *waited = true;
    tokio::time::sleep(wait.to_std().unwrap_or_default()).await;
    report.search = None;
    true
}

fn rate_limited(reset: DateTime<Utc>) -> AppError {
    AppError::Http(FetchError::RateLimited {
        status: 403,
        retry_at: Some(reset),
    })
}

fn relations(repos: &[OssRepo]) -> HashMap<String, Relation> {
    repos
        .iter()
        .map(|r| {
            (
                r.repo.full_name.to_lowercase(),
                Relation {
                    following: r.following(),
                    starred: r.starred,
                },
            )
        })
        .collect()
}

/// Scores every contribution against the profile and your relation to its
/// project.
fn score_all(
    contributions: &[Contribution],
    relation: &HashMap<String, Relation>,
    profile: &MatchProfile,
    now: DateTime<Utc>,
) -> Vec<Scored> {
    contributions
        .iter()
        .map(|c| Scored {
            score: contrib::score(
                c,
                profile,
                relation
                    .get(&c.issue.repo.to_lowercase())
                    .copied()
                    .unwrap_or_default(),
                now,
            ),
            contribution: c.clone(),
        })
        .collect()
}
