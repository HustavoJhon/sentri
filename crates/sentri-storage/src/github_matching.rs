//! Exclusions and the stored technology profile (migration 0012).

use chrono::{DateTime, Utc};
use sentri_core::github::{Exclusions, TechProfile};
use sqlx::Row;

use crate::time::to_db;
use crate::{StorageError, Store};

/// What an exclusion leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExclusionKind {
    /// One of your repositories (`owner/name`).
    Repo,
    /// A technology id or language name.
    Tech,
}

impl ExclusionKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Repo => "repo",
            Self::Tech => "tech",
        }
    }
}

impl Store {
    pub async fn github_exclusions(&self, account: &str) -> Result<Exclusions, StorageError> {
        let rows = sqlx::query("SELECT kind, key FROM github_exclusions WHERE account = ?")
            .bind(account.to_ascii_lowercase())
            .fetch_all(&self.pool)
            .await?;
        let mut out = Exclusions::default();
        for row in rows {
            let key: String = row.try_get("key")?;
            match row.try_get::<String, _>("kind")?.as_str() {
                "repo" => out.repos.insert(key),
                _ => out.techs.insert(key),
            };
        }
        Ok(out)
    }

    /// Excludes (or includes again) a repository or technology. Keys are
    /// stored lowercase. Returns whether anything changed.
    pub async fn set_github_exclusion(
        &self,
        account: &str,
        kind: ExclusionKind,
        key: &str,
        excluded: bool,
        at: DateTime<Utc>,
    ) -> Result<bool, StorageError> {
        let key = sentri_core::text::clean(key, 200).to_lowercase();
        if key.is_empty() {
            return Ok(false);
        }
        let account = account.to_ascii_lowercase();
        let done = if excluded {
            sqlx::query(
                "INSERT OR IGNORE INTO github_exclusions (account, kind, key, created_at)
                 VALUES (?, ?, ?, ?)",
            )
            .bind(&account)
            .bind(kind.as_str())
            .bind(&key)
            .bind(to_db(at))
            .execute(&self.pool)
            .await?
        } else {
            sqlx::query("DELETE FROM github_exclusions WHERE account = ? AND kind = ? AND key = ?")
                .bind(&account)
                .bind(kind.as_str())
                .bind(&key)
                .execute(&self.pool)
                .await?
        };
        Ok(done.rows_affected() > 0)
    }

    pub async fn save_match_profile(
        &self,
        account: &str,
        profile: &TechProfile,
        at: DateTime<Utc>,
    ) -> Result<(), StorageError> {
        let json =
            serde_json::to_string(profile).map_err(|e| StorageError::Invalid(e.to_string()))?;
        sqlx::query(
            "INSERT OR REPLACE INTO github_match_profile (account, profile, built_at)
             VALUES (?, ?, ?)",
        )
        .bind(account.to_ascii_lowercase())
        .bind(json)
        .bind(to_db(at))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The stored profile; `None` before the first build (or if a newer
    /// version wrote one this version cannot read).
    pub async fn match_profile(&self, account: &str) -> Result<Option<TechProfile>, StorageError> {
        let json: Option<String> =
            sqlx::query_scalar("SELECT profile FROM github_match_profile WHERE account = ?")
                .bind(account.to_ascii_lowercase())
                .fetch_optional(&self.pool)
                .await?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }
}
