//! GitHub "My Projects" (migration 0009): repositories, their analysis,
//! daily counters, sync state and HTTP validators.
//!
//! Writes never delete a repository: one that disappears from the listing
//! is marked `missing_since` and stays readable offline.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use sentri_core::github::{Analysis, Project, Repo, Snapshot};
use sqlx::Row;

use crate::source_state::backoff;
use crate::time::{opt_from_db, opt_to_db, to_db};
use crate::{StorageError, Store};

/// Snapshots older than this are pruned (growth only looks 30 days back;
/// a year keeps room for longer views later).
pub const SNAPSHOT_RETENTION_DAYS: i64 = 400;

/// Sync bookkeeping for one account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitHubSync {
    pub account: String,
    /// Last successful listing.
    pub listed_at: Option<DateTime<Utc>>,
    /// Last sync that finished analyzing everything it had to.
    pub analyzed_at: Option<DateTime<Utc>>,
    pub rate_limit: Option<i64>,
    pub rate_remaining: Option<i64>,
    pub rate_reset_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i64,
    /// While in the future, automatic syncs are skipped.
    pub next_attempt_at: Option<DateTime<Utc>>,
}

impl GitHubSync {
    pub fn backing_off(&self, now: DateTime<Utc>) -> bool {
        self.next_attempt_at.is_some_and(|t| t > now)
    }
}

/// Cached validators of one API URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HttpValidators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

fn json<T: serde::de::DeserializeOwned>(
    text: &str,
    column: &'static str,
) -> Result<T, StorageError> {
    serde_json::from_str(text).map_err(|_| StorageError::Corrupt {
        column,
        value: text.chars().take(80).collect(),
    })
}

fn to_json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".into())
}

fn count(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn sync_from_row(row: &sqlx::sqlite::SqliteRow) -> Result<GitHubSync, StorageError> {
    Ok(GitHubSync {
        account: row.try_get("account")?,
        listed_at: opt_from_db(row.try_get("listed_at")?, "listed_at")?,
        analyzed_at: opt_from_db(row.try_get("analyzed_at")?, "analyzed_at")?,
        rate_limit: row.try_get("rate_limit")?,
        rate_remaining: row.try_get("rate_remaining")?,
        rate_reset_at: opt_from_db(row.try_get("rate_reset_at")?, "rate_reset_at")?,
        last_error: row.try_get("last_error")?,
        last_error_at: opt_from_db(row.try_get("last_error_at")?, "last_error_at")?,
        consecutive_failures: row.try_get("consecutive_failures")?,
        next_attempt_at: opt_from_db(row.try_get("next_attempt_at")?, "next_attempt_at")?,
    })
}

impl Store {
    /// Every stored repository of `account` with its analysis and
    /// snapshots (oldest first). Two queries, whatever the count.
    pub async fn github_projects(&self, account: &str) -> Result<Vec<Project>, StorageError> {
        self.github_projects_since(account, NaiveDate::MIN).await
    }

    /// Like [`Self::github_projects`], loading only snapshots from `since`
    /// on: growth looks at a short window, and older rows are most of the
    /// table after months of daily syncs.
    pub async fn github_projects_since(
        &self,
        account: &str,
        since: NaiveDate,
    ) -> Result<Vec<Project>, StorageError> {
        let account = account.to_ascii_lowercase();
        let rows = sqlx::query(
            "SELECT id, repo, analysis, missing_since FROM github_repos
             WHERE account = ? ORDER BY pushed_at DESC, full_name",
        )
        .bind(&account)
        .fetch_all(&self.pool)
        .await?;
        let mut projects = Vec::with_capacity(rows.len());
        let mut index = std::collections::HashMap::new();
        for row in &rows {
            let id: i64 = row.try_get("id")?;
            let repo: String = row.try_get("repo")?;
            let analysis: Option<String> = row.try_get("analysis")?;
            index.insert(id, projects.len());
            projects.push(Project {
                repo: json::<Repo>(&repo, "github_repos.repo")?,
                analysis: analysis
                    .as_deref()
                    .map(|a| json::<Analysis>(a, "github_repos.analysis"))
                    .transpose()?,
                snapshots: Vec::new(),
                missing_since: opt_from_db(row.try_get("missing_since")?, "missing_since")?,
            });
        }
        let snapshots = sqlx::query(
            "SELECT s.repo_id, s.day, s.stars, s.forks, s.open_issues
             FROM github_repo_snapshots s JOIN github_repos r ON r.id = s.repo_id
             WHERE r.account = ? AND s.day >= ? ORDER BY s.repo_id, s.day",
        )
        .bind(&account)
        .bind(since.to_string())
        .fetch_all(&self.pool)
        .await?;
        for row in &snapshots {
            let id: i64 = row.try_get("repo_id")?;
            let Some(&i) = index.get(&id) else { continue };
            let day: String = row.try_get("day")?;
            let unsigned = |name: &'static str| -> Result<u64, StorageError> {
                let v: i64 = row.try_get(name)?;
                Ok(u64::try_from(v).unwrap_or(0))
            };
            projects[i].snapshots.push(Snapshot {
                day: day
                    .parse::<NaiveDate>()
                    .map_err(|_| StorageError::Corrupt {
                        column: "github_repo_snapshots.day",
                        value: day.clone(),
                    })?,
                stars: unsigned("stars")?,
                forks: unsigned("forks")?,
                open_issues: unsigned("open_issues")?,
            });
        }
        Ok(projects)
    }

    /// Stores a listing page: inserts or updates each repository (keeping
    /// its analysis), clears `missing_since` and records today's counters.
    /// One transaction.
    pub async fn save_github_repos(
        &self,
        account: &str,
        repos: &[Repo],
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let account = account.to_ascii_lowercase();
        let day = now.date_naive().to_string();
        let oldest = (now - Duration::days(SNAPSHOT_RETENTION_DAYS))
            .date_naive()
            .to_string();
        let mut tx = self.pool.begin().await?;
        for repo in repos {
            sqlx::query(
                "INSERT INTO github_repos (id, account, full_name, repo, pushed_at, listed_at)
                 VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET
                    account = excluded.account, full_name = excluded.full_name,
                    repo = excluded.repo, pushed_at = excluded.pushed_at,
                    listed_at = excluded.listed_at, missing_since = NULL",
            )
            .bind(repo.id)
            .bind(&account)
            .bind(&repo.full_name)
            .bind(to_json(repo))
            .bind(opt_to_db(repo.pushed_at))
            .bind(to_db(now))
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT OR REPLACE INTO github_repo_snapshots
                    (repo_id, day, stars, forks, open_issues) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(repo.id)
            .bind(&day)
            .bind(count(repo.stars))
            .bind(count(repo.forks))
            .bind(count(repo.open_issues))
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM github_repo_snapshots WHERE repo_id = ? AND day < ?")
                .bind(repo.id)
                .bind(&oldest)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Marks repositories of `account` that a complete listing did not
    /// include. Returns how many were newly marked. Nothing is deleted.
    pub async fn mark_missing_github_repos(
        &self,
        account: &str,
        listed: &[i64],
        now: DateTime<Utc>,
    ) -> Result<u64, StorageError> {
        let ids = serde_json::to_string(listed).unwrap_or_else(|_| "[]".into());
        let done = sqlx::query(
            "UPDATE github_repos SET missing_since = ?
             WHERE account = ? AND missing_since IS NULL
               AND id NOT IN (SELECT value FROM json_each(?))",
        )
        .bind(to_db(now))
        .bind(account.to_ascii_lowercase())
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Stores the analysis of one repository.
    pub async fn save_github_analysis(
        &self,
        id: i64,
        analysis: &Analysis,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE github_repos SET analysis = ?, analyzed_at = ? WHERE id = ?")
            .bind(to_json(analysis))
            .bind(to_db(now))
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn github_sync(&self, account: &str) -> Result<GitHubSync, StorageError> {
        let account = account.to_ascii_lowercase();
        let row = sqlx::query("SELECT * FROM github_sync WHERE account = ?")
            .bind(&account)
            .fetch_optional(&self.pool)
            .await?;
        match row {
            Some(row) => sync_from_row(&row),
            None => Ok(GitHubSync {
                account,
                ..GitHubSync::default()
            }),
        }
    }

    /// Writes the whole sync state.
    pub async fn save_github_sync(&self, sync: &GitHubSync) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT OR REPLACE INTO github_sync (account, listed_at, analyzed_at, rate_limit,
                rate_remaining, rate_reset_at, last_error, last_error_at,
                consecutive_failures, next_attempt_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(sync.account.to_ascii_lowercase())
        .bind(opt_to_db(sync.listed_at))
        .bind(opt_to_db(sync.analyzed_at))
        .bind(sync.rate_limit)
        .bind(sync.rate_remaining)
        .bind(opt_to_db(sync.rate_reset_at))
        .bind(
            sync.last_error
                .as_deref()
                .map(|e| sentri_core::text::clean(e, 500)),
        )
        .bind(opt_to_db(sync.last_error_at))
        .bind(sync.consecutive_failures)
        .bind(opt_to_db(sync.next_attempt_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a failed sync and schedules the next automatic attempt with
    /// the same back-off as sources, or at `retry_at` when GitHub said when.
    pub async fn record_github_failure(
        &self,
        account: &str,
        error: &str,
        retry_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<GitHubSync, StorageError> {
        let mut sync = self.github_sync(account).await?;
        sync.consecutive_failures += 1;
        sync.last_error = Some(error.to_owned());
        sync.last_error_at = Some(now);
        let backoff_until = now + backoff(sync.consecutive_failures);
        sync.next_attempt_at = Some(retry_at.map_or(backoff_until, |r| r.max(now)));
        self.save_github_sync(&sync).await?;
        Ok(sync)
    }

    pub async fn github_validators(&self, url: &str) -> Result<HttpValidators, StorageError> {
        let row = sqlx::query("SELECT etag, last_modified FROM github_http_cache WHERE url = ?")
            .bind(url)
            .fetch_optional(&self.pool)
            .await?;
        Ok(match row {
            Some(row) => HttpValidators {
                etag: row.try_get("etag")?,
                last_modified: row.try_get("last_modified")?,
            },
            None => HttpValidators::default(),
        })
    }

    pub async fn save_github_validators(
        &self,
        url: &str,
        validators: &HttpValidators,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT OR REPLACE INTO github_http_cache (url, etag, last_modified, checked_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(url)
        .bind(&validators.etag)
        .bind(&validators.last_modified)
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
