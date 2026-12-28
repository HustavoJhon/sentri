//! GitHub "Explore" (migration 0013), "Open Source" and "Contributions" (0010): projects you
//! star or follow, their activity, issues for contributors, your choices
//! and notes, and per-resource sync state.
//!
//! Nothing you decided is deleted by a sync: tracking and issue marks live
//! in their own tables. Only unmarked cached issues are pruned.

use chrono::{DateTime, Utc};
use sentri_core::github::{
    Contribution, Found, Issue, IssueMark, Mark, OssRepo, Repo, RepoActivity, Track, Tracking,
    Trend,
};
use sqlx::Row;

use crate::source_state::backoff;
use crate::time::{opt_from_db, opt_to_db, to_db};
use crate::{StorageError, Store};

/// Resources synced separately.
pub mod resource {
    pub const STARS: &str = "stars";
    pub const ACTIVITY: &str = "activity";
    pub const ISSUES: &str = "issues";
    pub const EXPLORE: &str = "explore";
}

/// Sync state of one resource.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ResourceSync {
    pub account: String,
    pub resource: String,
    pub synced_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTime<Utc>>,
    pub consecutive_failures: i64,
    pub next_attempt_at: Option<DateTime<Utc>>,
    /// The quota of this resource, when GitHub counts it apart (search).
    pub rate_limit: Option<i64>,
    pub rate_remaining: Option<i64>,
    pub rate_reset_at: Option<DateTime<Utc>>,
}

impl ResourceSync {
    pub fn backing_off(&self, now: DateTime<Utc>) -> bool {
        self.next_attempt_at.is_some_and(|t| t > now)
    }

    /// Its own quota is spent until this time.
    pub fn exhausted_until(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        (self.rate_remaining == Some(0))
            .then_some(self.rate_reset_at)
            .flatten()
            .filter(|t| *t > now)
    }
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

/// Notes are plain text, at most 2000 characters; empty means none.
fn clean_note(note: Option<&str>) -> Option<String> {
    note.map(|n| sentri_core::text::clean(n, 2000))
        .filter(|n| !n.is_empty())
}

fn tracking_from(row: &sqlx::sqlite::SqliteRow) -> Result<Tracking, StorageError> {
    let state: Option<String> = row.try_get("t_state")?;
    Ok(Tracking {
        track: state.as_deref().and_then(Track::parse),
        note: row.try_get("t_note")?,
        updated_at: opt_from_db(row.try_get("t_updated_at")?, "github_tracking.updated_at")?,
    })
}

impl Store {
    /// Stores a page of stars: repository metadata (keeping any activity
    /// already stored) and the star itself. One transaction.
    pub async fn save_github_stars(
        &self,
        account: &str,
        stars: &[(Repo, Option<DateTime<Utc>>)],
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let account = account.to_ascii_lowercase();
        let mut tx = self.pool.begin().await?;
        for (repo, starred_at) in stars {
            upsert_repo(&mut tx, repo, now).await?;
            sqlx::query(
                "INSERT INTO github_stars (account, repo_id, starred_at, listed_at, missing_since)
                 VALUES (?, ?, ?, ?, NULL)
                 ON CONFLICT (account, repo_id) DO UPDATE SET
                    starred_at = COALESCE(excluded.starred_at, starred_at),
                    listed_at = excluded.listed_at, missing_since = NULL",
            )
            .bind(&account)
            .bind(repo.id)
            .bind(opt_to_db(*starred_at))
            .bind(to_db(now))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Marks stars missing from a complete listing (removed on GitHub).
    /// Nothing is deleted.
    pub async fn mark_unstarred(
        &self,
        account: &str,
        listed: &[i64],
        now: DateTime<Utc>,
    ) -> Result<u64, StorageError> {
        let ids = serde_json::to_string(listed).unwrap_or_else(|_| "[]".into());
        let done = sqlx::query(
            "UPDATE github_stars SET missing_since = ?
             WHERE account = ? AND missing_since IS NULL
               AND repo_id NOT IN (SELECT value FROM json_each(?))",
        )
        .bind(to_db(now))
        .bind(account.to_ascii_lowercase())
        .bind(ids)
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Stores one repository's metadata (followed by name, or seen in
    /// issue search), keeping its activity.
    pub async fn save_oss_repo(&self, repo: &Repo, now: DateTime<Utc>) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        upsert_repo(&mut tx, repo, now).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Stores a repository only when unknown (tracking needs its row;
    /// fresher metadata is never replaced by an older copy).
    pub async fn save_oss_repo_if_missing(
        &self,
        repo: &Repo,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT OR IGNORE INTO github_oss_repos (id, full_name, repo, pushed_at, fetched_at)
             VALUES (?, ?, ?, ?, ?)",
        )
        .bind(repo.id)
        .bind(&repo.full_name)
        .bind(to_json(repo))
        .bind(opt_to_db(repo.pushed_at))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn save_oss_activity(
        &self,
        repo_id: i64,
        activity: &RepoActivity,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query("UPDATE github_oss_repos SET activity = ?, activity_at = ? WHERE id = ?")
            .bind(to_json(activity))
            .bind(to_db(now))
            .bind(repo_id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Projects of the Open Source tab: currently starred by `account`, or
    /// tracked (followed, ignored or noted) whatever their star.
    pub async fn oss_repos(&self, account: &str) -> Result<Vec<OssRepo>, StorageError> {
        let rows = sqlx::query(
            "SELECT r.repo, r.activity, s.starred_at, s.missing_since, s.repo_id AS s_id,
                    t.state AS t_state, t.note AS t_note, t.updated_at AS t_updated_at
             FROM github_oss_repos r
             LEFT JOIN github_stars s ON s.repo_id = r.id AND s.account = ?
             LEFT JOIN github_tracking t ON t.repo_id = r.id
             WHERE (s.repo_id IS NOT NULL AND s.missing_since IS NULL) OR t.repo_id IS NOT NULL
             ORDER BY r.pushed_at DESC, r.full_name",
        )
        .bind(account.to_ascii_lowercase())
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let repo: String = row.try_get("repo")?;
                let activity: Option<String> = row.try_get("activity")?;
                let star: Option<i64> = row.try_get("s_id")?;
                let missing = opt_from_db(row.try_get("missing_since")?, "missing_since")?;
                Ok(OssRepo {
                    repo: json(&repo, "github_oss_repos.repo")?,
                    starred: star.is_some() && missing.is_none(),
                    starred_at: opt_from_db(row.try_get("starred_at")?, "starred_at")?,
                    unstarred_since: missing,
                    activity: activity
                        .as_deref()
                        .map(|a| json(a, "github_oss_repos.activity"))
                        .transpose()?,
                    tracking: tracking_from(row)?,
                })
            })
            .collect()
    }

    /// Stored metadata of repositories by `owner/name` (any case).
    pub async fn oss_repos_named(&self, names: &[String]) -> Result<Vec<Repo>, StorageError> {
        let lower: Vec<String> = names.iter().map(|n| n.to_lowercase()).collect();
        let rows = sqlx::query(
            "SELECT repo FROM github_oss_repos
             WHERE lower(full_name) IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(&lower).unwrap_or_else(|_| "[]".into()))
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let repo: String = row.try_get("repo")?;
                json(&repo, "github_oss_repos.repo")
            })
            .collect()
    }

    /// When each repository's metadata was fetched, by lowercase name.
    pub async fn oss_repo_fetched(
        &self,
    ) -> Result<std::collections::HashMap<String, DateTime<Utc>>, StorageError> {
        let rows = sqlx::query("SELECT full_name, fetched_at FROM github_oss_repos")
            .fetch_all(&self.pool)
            .await?;
        let mut out = std::collections::HashMap::new();
        for row in &rows {
            let name: String = row.try_get("full_name")?;
            if let Some(t) = opt_from_db(row.try_get("fetched_at")?, "fetched_at")? {
                out.insert(name.to_lowercase(), t);
            }
        }
        Ok(out)
    }

    /// Follows, ignores or clears a project. The note is kept.
    pub async fn set_github_tracking(
        &self,
        repo: &Repo,
        track: Option<Track>,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO github_tracking (repo_id, full_name, state, note, updated_at)
             VALUES (?, ?, ?, NULL, ?)
             ON CONFLICT (repo_id) DO UPDATE SET
                state = excluded.state, full_name = excluded.full_name,
                updated_at = excluded.updated_at",
        )
        .bind(repo.id)
        .bind(&repo.full_name)
        .bind(track.map(Track::as_str))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        self.forget_empty_tracking().await
    }

    /// Sets or clears a project note. The follow state is kept.
    pub async fn set_github_repo_note(
        &self,
        repo: &Repo,
        note: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO github_tracking (repo_id, full_name, state, note, updated_at)
             VALUES (?, ?, NULL, ?, ?)
             ON CONFLICT (repo_id) DO UPDATE SET
                note = excluded.note, full_name = excluded.full_name,
                updated_at = excluded.updated_at",
        )
        .bind(repo.id)
        .bind(&repo.full_name)
        .bind(clean_note(note))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        self.forget_empty_tracking().await
    }

    async fn forget_empty_tracking(&self) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM github_tracking WHERE state IS NULL AND note IS NULL")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Stores issues a search returned (`language` = the search's
    /// `language:`), refreshing their content and `last_seen_at`.
    pub async fn save_github_issues(
        &self,
        found: &[(Issue, Option<String>)],
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let mut tx = self.pool.begin().await?;
        for (issue, language) in found {
            sqlx::query(
                "INSERT INTO github_issues (id, repo, issue, language, updated_at,
                    first_seen_at, last_seen_at)
                 VALUES (?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET
                    repo = excluded.repo, issue = excluded.issue,
                    language = COALESCE(excluded.language, language),
                    updated_at = excluded.updated_at, last_seen_at = excluded.last_seen_at",
            )
            .bind(issue.id)
            .bind(&issue.repo)
            .bind(to_json(issue))
            .bind(language)
            .bind(opt_to_db(issue.updated_at))
            .bind(to_db(now))
            .bind(to_db(now))
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces one issue after a direct refresh. An open issue counts as
    /// seen now; a closed one keeps its last sighting.
    pub async fn update_github_issue(
        &self,
        issue: &Issue,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "UPDATE github_issues SET issue = ?, updated_at = ?,
                last_seen_at = CASE WHEN ? THEN ? ELSE last_seen_at END
             WHERE id = ?",
        )
        .bind(to_json(issue))
        .bind(opt_to_db(issue.updated_at))
        .bind(issue.open)
        .bind(to_db(now))
        .bind(issue.id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Cached issues seen since `seen_since`, plus every issue you saved,
    /// dismissed or noted, with stored repository metadata.
    pub async fn github_contributions(
        &self,
        seen_since: DateTime<Utc>,
    ) -> Result<Vec<Contribution>, StorageError> {
        let rows = sqlx::query(
            "SELECT i.issue, i.language, i.first_seen_at, i.last_seen_at,
                    m.state AS m_state, m.note AS m_note, m.updated_at AS m_updated_at,
                    (SELECT r.repo FROM github_oss_repos r
                     WHERE r.full_name = i.repo COLLATE NOCASE LIMIT 1) AS repo_meta
             FROM github_issues i
             LEFT JOIN github_issue_marks m ON m.issue_id = i.id
             WHERE i.last_seen_at >= ? OR m.issue_id IS NOT NULL
             ORDER BY i.updated_at DESC",
        )
        .bind(to_db(seen_since))
        .fetch_all(&self.pool)
        .await?;
        rows.iter()
            .map(|row| {
                let issue: String = row.try_get("issue")?;
                let state: Option<String> = row.try_get("m_state")?;
                let meta: Option<String> = row.try_get("repo_meta")?;
                Ok(Contribution {
                    issue: json(&issue, "github_issues.issue")?,
                    language: row.try_get("language")?,
                    first_seen_at: opt_from_db(row.try_get("first_seen_at")?, "first_seen_at")?,
                    last_seen_at: opt_from_db(row.try_get("last_seen_at")?, "last_seen_at")?,
                    mark: IssueMark {
                        mark: state.as_deref().and_then(Mark::parse),
                        note: row.try_get("m_note")?,
                        updated_at: opt_from_db(
                            row.try_get("m_updated_at")?,
                            "github_issue_marks.updated_at",
                        )?,
                    },
                    repo: meta
                        .as_deref()
                        .map(|m| json(m, "github_oss_repos.repo"))
                        .transpose()?,
                })
            })
            .collect()
    }

    /// Saves, dismisses or clears an issue. The note is kept.
    pub async fn set_github_issue_mark(
        &self,
        issue_id: i64,
        mark: Option<Mark>,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO github_issue_marks (issue_id, state, note, updated_at)
             VALUES (?, ?, NULL, ?)
             ON CONFLICT (issue_id) DO UPDATE SET
                state = excluded.state, updated_at = excluded.updated_at",
        )
        .bind(issue_id)
        .bind(mark.map(Mark::as_str))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        self.forget_empty_marks().await
    }

    pub async fn set_github_issue_note(
        &self,
        issue_id: i64,
        note: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT INTO github_issue_marks (issue_id, state, note, updated_at)
             VALUES (?, NULL, ?, ?)
             ON CONFLICT (issue_id) DO UPDATE SET
                note = excluded.note, updated_at = excluded.updated_at",
        )
        .bind(issue_id)
        .bind(clean_note(note))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        self.forget_empty_marks().await
    }

    async fn forget_empty_marks(&self) -> Result<(), StorageError> {
        sqlx::query("DELETE FROM github_issue_marks WHERE state IS NULL AND note IS NULL")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Deletes cached issues not seen since `before` that you never
    /// marked. Returns how many.
    pub async fn prune_github_issues(&self, before: DateTime<Utc>) -> Result<u64, StorageError> {
        let done = sqlx::query(
            "DELETE FROM github_issues WHERE last_seen_at < ?
               AND id NOT IN (SELECT issue_id FROM github_issue_marks)",
        )
        .bind(to_db(before))
        .execute(&self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Replaces the GitHub Trending lists of `account`.
    pub async fn save_github_trends(
        &self,
        account: &str,
        trends: &[Trend],
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        self.save_explore(account, "trending", &trends, now).await
    }

    /// Replaces the projects found by searches for `account`.
    pub async fn save_github_found(
        &self,
        account: &str,
        found: &[Found],
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        self.save_explore(account, "found", &found, now).await
    }

    /// When the trending lists of `account` were read.
    pub async fn github_trends_at(
        &self,
        account: &str,
    ) -> Result<Option<DateTime<Utc>>, StorageError> {
        let at: Option<i64> = sqlx::query_scalar(
            "SELECT fetched_at FROM github_explore WHERE account = ? AND list = 'trending'",
        )
        .bind(account.to_ascii_lowercase())
        .fetch_optional(&self.pool)
        .await?;
        opt_from_db(at, "github_explore.fetched_at")
    }

    pub async fn github_trends(&self, account: &str) -> Result<Vec<Trend>, StorageError> {
        self.explore(account, "trending").await
    }

    pub async fn github_found(&self, account: &str) -> Result<Vec<Found>, StorageError> {
        self.explore(account, "found").await
    }

    async fn save_explore<T: serde::Serialize>(
        &self,
        account: &str,
        list: &str,
        payload: &T,
        now: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT OR REPLACE INTO github_explore (account, list, payload, fetched_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(account.to_ascii_lowercase())
        .bind(list)
        .bind(to_json(payload))
        .bind(to_db(now))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// A cached list; empty before the first sync, or if another version
    /// wrote one this version cannot read (the next sync replaces it).
    async fn explore<T: serde::de::DeserializeOwned>(
        &self,
        account: &str,
        list: &str,
    ) -> Result<Vec<T>, StorageError> {
        let payload: Option<String> =
            sqlx::query_scalar("SELECT payload FROM github_explore WHERE account = ? AND list = ?")
                .bind(account.to_ascii_lowercase())
                .bind(list)
                .fetch_optional(&self.pool)
                .await?;
        Ok(payload
            .and_then(|p| serde_json::from_str(&p).ok())
            .unwrap_or_default())
    }

    pub async fn github_resource(
        &self,
        account: &str,
        resource: &str,
    ) -> Result<ResourceSync, StorageError> {
        let account = account.to_ascii_lowercase();
        let row =
            sqlx::query("SELECT * FROM github_sync_resources WHERE account = ? AND resource = ?")
                .bind(&account)
                .bind(resource)
                .fetch_optional(&self.pool)
                .await?;
        let Some(row) = row else {
            return Ok(ResourceSync {
                account,
                resource: resource.to_owned(),
                ..ResourceSync::default()
            });
        };
        Ok(ResourceSync {
            account: row.try_get("account")?,
            resource: row.try_get("resource")?,
            synced_at: opt_from_db(row.try_get("synced_at")?, "synced_at")?,
            last_error: row.try_get("last_error")?,
            last_error_at: opt_from_db(row.try_get("last_error_at")?, "last_error_at")?,
            consecutive_failures: row.try_get("consecutive_failures")?,
            next_attempt_at: opt_from_db(row.try_get("next_attempt_at")?, "next_attempt_at")?,
            rate_limit: row.try_get("rate_limit")?,
            rate_remaining: row.try_get("rate_remaining")?,
            rate_reset_at: opt_from_db(row.try_get("rate_reset_at")?, "rate_reset_at")?,
        })
    }

    pub async fn save_github_resource(&self, sync: &ResourceSync) -> Result<(), StorageError> {
        sqlx::query(
            "INSERT OR REPLACE INTO github_sync_resources (account, resource, synced_at,
                last_error, last_error_at, consecutive_failures, next_attempt_at,
                rate_limit, rate_remaining, rate_reset_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(sync.account.to_ascii_lowercase())
        .bind(&sync.resource)
        .bind(opt_to_db(sync.synced_at))
        .bind(
            sync.last_error
                .as_deref()
                .map(|e| sentri_core::text::clean(e, 500)),
        )
        .bind(opt_to_db(sync.last_error_at))
        .bind(sync.consecutive_failures)
        .bind(opt_to_db(sync.next_attempt_at))
        .bind(sync.rate_limit)
        .bind(sync.rate_remaining)
        .bind(opt_to_db(sync.rate_reset_at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Records a failure with the sources' back-off, or GitHub's retry time.
    pub async fn record_github_resource_failure(
        &self,
        account: &str,
        resource: &str,
        error: &str,
        retry_at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> Result<ResourceSync, StorageError> {
        let mut sync = self.github_resource(account, resource).await?;
        sync.consecutive_failures += 1;
        sync.last_error = Some(error.to_owned());
        sync.last_error_at = Some(now);
        let backoff_until = now + backoff(sync.consecutive_failures);
        sync.next_attempt_at = Some(retry_at.map_or(backoff_until, |r| r.max(now)));
        self.save_github_resource(&sync).await?;
        Ok(sync)
    }
}

async fn upsert_repo(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    repo: &Repo,
    now: DateTime<Utc>,
) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT INTO github_oss_repos (id, full_name, repo, pushed_at, fetched_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET
            full_name = excluded.full_name, repo = excluded.repo,
            pushed_at = excluded.pushed_at, fetched_at = excluded.fetched_at",
    )
    .bind(repo.id)
    .bind(&repo.full_name)
    .bind(to_json(repo))
    .bind(opt_to_db(repo.pushed_at))
    .bind(to_db(now))
    .execute(&mut **tx)
    .await?;
    Ok(())
}
