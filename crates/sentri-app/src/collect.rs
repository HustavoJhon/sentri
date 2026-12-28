//! "Collect" use case: run every enabled connector independently.

use std::time::Duration;

use chrono::Utc;
use sentri_core::{Level, SourceKind};
use sentri_sources::{Connector, SourceSpec};

use crate::{Sentri, SourceConfig};

/// Outcome of one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectReport {
    pub source: String,
    /// `(items seen, items new)` or the error message.
    pub result: Result<(i64, i64), String>,
    /// Extra information: "not modified", "backing off until …".
    pub note: Option<String>,
}

/// Builds the connector spec, reading the token from the environment.
fn spec(config: &SourceConfig) -> SourceSpec {
    let token = config.token_env.as_deref().and_then(|var| {
        let value = std::env::var(var).ok().filter(|v| !v.trim().is_empty());
        if value.is_none() {
            tracing::debug!(source = %config.name, var, "token variable not set");
        }
        value
    });
    SourceSpec {
        name: config.name.clone(),
        kind: config.kind,
        url: config.url.clone(),
        query: config.query.clone(),
        target: config.target.clone(),
        category: config.category,
        tags: config.tags.clone(),
        max_items: config.max_items,
        max_age_days: config.max_age_days,
        title_keywords: config.title_keywords.clone(),
        token,
        content: config.content,
        stance: config.stance,
    }
}

/// A `query` that searches jobs with the technologies of your GitHub
/// projects.
pub const GITHUB_QUERY: &str = "@github";

const NO_GITHUB: &str = "waiting for your GitHub technologies (run `sentri github sync`)";

/// A source with the week's GitHub Trending (`query = "weekly"`). It reads the
/// lists Explore uses, with your main languages; other queries go through
/// the connector.
pub(crate) fn follows_week(source: &SourceConfig) -> bool {
    source.kind == SourceKind::GitHub
        && source.target.as_deref() == Some("trending")
        && source.query.as_deref().map(str::trim) == Some("weekly")
}

/// Himalayas seniority levels worth reading for someone at `level`.
const fn himalayas_levels(level: Level) -> Option<&'static str> {
    match level {
        Level::Any => None,
        Level::Trainee | Level::Junior => Some("Entry-level"),
        Level::Mid => Some("Mid-level"),
        Level::Senior => Some("Mid-level,Senior"),
        Level::Lead => Some("Senior,Manager,Director"),
    }
}

/// Converts a form draft into a source configuration.
pub fn draft_config(d: &crate::settings::SourceDraft) -> Result<SourceConfig, String> {
    Ok(SourceConfig {
        name: d.name.trim().to_owned(),
        kind: d
            .kind
            .parse()
            .map_err(|e: sentri_core::ParseError| e.to_string())?,
        enabled: d.enabled,
        url: Some(d.url.trim().to_owned()),
        query: None,
        target: None,
        category: if d.category.trim().is_empty() {
            None
        } else {
            Some(
                d.category
                    .parse()
                    .map_err(|e: sentri_core::ParseError| e.to_string())?,
            )
        },
        tags: Vec::new(),
        max_items: 50,
        max_age_days: None,
        title_keywords: Vec::new(),
        token_env: None,
        content: if d.content == "news" {
            sentri_core::ContentKind::News
        } else {
            sentri_core::ContentKind::Opportunity
        },
        stance: None,
    })
}

/// Why a source must not be requested yet, for platforms that limit how
/// often clients may ask (Remotive: about four times a day). Applies even to
/// forced refreshes; the results already stored keep being shown. A failed
/// request counts too, so errors cannot turn into a burst of retries.
pub fn too_soon(
    kind: SourceKind,
    state: &sentri_storage::SourceState,
    now: chrono::DateTime<Utc>,
) -> Option<String> {
    let minutes = kind.min_interval_minutes()?;
    let last = state.last_success_at.max(state.last_error_at)?;
    let next = last + chrono::Duration::minutes(minutes);
    (now < next).then(|| {
        format!(
            "{} allows one request every {} h; showing stored results until {}",
            kind.label(),
            minutes / 60,
            next.with_timezone(&chrono::Local).format("%H:%M")
        )
    })
}

impl Sentri {
    /// The connector spec with what depends on you: job sources without a
    /// `target` follow your level, and `query = "@github"` becomes your main
    /// technologies. `None` when there are no technologies to search yet.
    async fn personal_spec(&self, source: &SourceConfig) -> Option<SourceSpec> {
        let mut spec = spec(source);
        if source.kind != SourceKind::Himalayas {
            return Some(spec);
        }
        let own_level = spec
            .url
            .as_deref()
            .is_some_and(|u| u.contains("seniority="));
        if spec.target.is_none() && !own_level {
            spec.target = himalayas_levels(self.config().profile.level).map(str::to_owned);
        }
        if spec.query.as_deref().map(str::trim) == Some(GITHUB_QUERY) {
            let terms = self
                .match_profile()
                .await
                .ok()
                .flatten()
                .map(|p| p.job_terms(sentri_sources::himalayas::MAX_QUERIES))
                .filter(|t| !t.is_empty())?;
            spec.query = Some(terms.join("|"));
        }
        Some(spec)
    }

    /// Fetches and parses a source without storing anything, to validate a
    /// URL and its format before saving it. Returns how many items it has.
    pub async fn test_source(&self, source: &SourceConfig) -> Result<usize, String> {
        let url = source.url.as_deref().unwrap_or_default().trim();
        // Peruanos.dev, hack0.dev, dev.events, Platzi, Get on Board,
        // Remotive and Himalayas have public defaults; a URL is optional.
        if !url.is_empty()
            || !matches!(
                source.kind,
                SourceKind::Peruanos
                    | SourceKind::Hack0
                    | SourceKind::DevEvents
                    | SourceKind::Platzi
                    | SourceKind::GetOnBoard
                    | SourceKind::Remotive
                    | SourceKind::Himalayas
            )
        {
            let normalized = url
                .strip_prefix("webcal://")
                .map_or_else(|| url.to_owned(), |r| format!("https://{r}"));
            sentri_core::CanonicalUrl::parse(&normalized).map_err(|e| e.to_string())?;
        }
        let spec = self
            .personal_spec(source)
            .await
            .ok_or_else(|| NO_GITHUB.to_owned())?;
        let connector = Connector::from_spec(spec).map_err(|e| e.to_string())?;
        let budget = Duration::from_secs(self.config().http.timeout_secs.saturating_mul(2));
        let items = tokio::time::timeout(budget, connector.fetch(self.http(), Utc::now()))
            .await
            .map_err(|_| format!("timed out after {}s", budget.as_secs()))?
            .map_err(|e| e.to_string())?;
        Ok(items.len())
    }

    /// Runs enabled sources (or only `only`), one after another to stay polite
    /// with rate limits. A failing source is recorded and skipped; sources
    /// that failed repeatedly are skipped until their back-off expires,
    /// unless requested explicitly with `only`.
    pub async fn collect(&self, only: Option<&str>) -> Vec<CollectReport> {
        let selected = self.selected_sources(only);
        let mut reports = Vec::with_capacity(selected.len());
        for source in selected {
            reports.push(self.collect_source(&source, only.is_some()).await);
        }
        reports
    }

    /// Runs every enabled source, up to `parallel` at a time, and hands each
    /// report to `on_report` as soon as that source finishes. Used on start-up
    /// so the interface fills in progressively instead of waiting for the
    /// slowest source. Returns how many sources ran.
    pub async fn collect_each(
        &self,
        parallel: usize,
        mut on_report: impl FnMut(CollectReport),
    ) -> usize {
        let selected = self.selected_sources(None);
        let total = selected.len();
        let permits = std::sync::Arc::new(tokio::sync::Semaphore::new(parallel.max(1)));
        let mut tasks = tokio::task::JoinSet::new();
        for source in selected {
            let app = self.clone();
            let permits = permits.clone();
            tasks.spawn(async move {
                let _permit = permits.acquire_owned().await;
                app.collect_source(&source, false).await
            });
        }
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok(report) => on_report(report),
                Err(error) => tracing::warn!(%error, "collection task failed"),
            }
        }
        total
    }

    /// Enabled sources, or only the one named `only` (enabled or not).
    fn selected_sources(&self, only: Option<&str>) -> Vec<SourceConfig> {
        self.config()
            .sources
            .iter()
            .filter(|s| only.map_or(s.enabled, |name| s.name == name))
            .cloned()
            .collect()
    }

    /// Collects one source, honoring its back-off unless `forced`.
    async fn collect_source(&self, source: &SourceConfig, forced: bool) -> CollectReport {
        let state = self
            .store()
            .source_state(&source.name)
            .await
            .unwrap_or_default();
        if let Some(note) = too_soon(source.kind, &state, Utc::now()) {
            tracing::info!(source = %source.name, %note, "skipped to respect the platform's request limit");
            return CollectReport {
                source: source.name.clone(),
                result: Ok((0, 0)),
                note: Some(note),
            };
        }
        if !forced && state.backing_off(Utc::now()) {
            let until = state
                .next_attempt_at
                .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
                .unwrap_or_default();
            return CollectReport {
                source: source.name.clone(),
                result: Ok((0, 0)),
                note: Some(format!(
                    "skipped after {} failures; retry after {until}",
                    state.consecutive_failures
                )),
            };
        }
        let (result, note) = match self.collect_one(source, &state).await {
            Ok((counts, note)) => (Ok(counts), note),
            Err(e) => (Err(e), None),
        };
        if let Err(error) = &result {
            tracing::warn!(source = %source.name, %error, "collection failed");
            let _ = self
                .store()
                .record_source_failure(&source.name, error, Utc::now())
                .await;
        }
        CollectReport {
            source: source.name.clone(),
            result,
            note,
        }
    }

    async fn collect_one(
        &self,
        source: &SourceConfig,
        state: &sentri_storage::SourceState,
    ) -> Result<((i64, i64), Option<String>), String> {
        let store = self.store();
        let run = store
            .start_run(&source.name, Utc::now())
            .await
            .map_err(|e| e.to_string())?;
        let result = self.fetch_and_store(source, state).await;
        let finish = match &result {
            Ok((counts, _)) => Ok(*counts),
            Err(e) => Err(e.as_str()),
        };
        store
            .finish_run(run, Utc::now(), finish)
            .await
            .map_err(|e| e.to_string())?;
        result
    }

    async fn fetch_and_store(
        &self,
        source: &SourceConfig,
        state: &sentri_storage::SourceState,
    ) -> Result<((i64, i64), Option<String>), String> {
        if follows_week(source) {
            let items = self
                .collect_trending(&source.name, source.max_items, Utc::now())
                .await
                .map_err(|e| e.to_string())?;
            self.store()
                .record_source_success(&source.name, None, None, Utc::now())
                .await
                .map_err(|e| e.to_string())?;
            return self.store_items(&items).await;
        }
        let Some(spec) = self.personal_spec(source).await else {
            return Ok(((0, 0), Some(NO_GITHUB.into())));
        };
        let connector = Connector::from_spec(spec).map_err(|e| e.to_string())?;
        // Generous bound on top of the per-request timeout, so a stuck source
        // can never block the others.
        let budget = Duration::from_secs(self.config().http.timeout_secs.saturating_mul(3));
        let validators = sentri_sources::Validators {
            etag: state.etag.clone(),
            last_modified: state.last_modified.clone(),
        };
        let fetched = tokio::time::timeout(
            budget,
            connector.fetch_incremental(self.http(), Utc::now(), &validators),
        )
        .await
        .map_err(|_| format!("timed out after {}s", budget.as_secs()))?
        .map_err(|e| e.to_string())?;
        let v = &fetched.validators;
        self.store()
            .record_source_success(
                &source.name,
                v.etag.as_deref(),
                v.last_modified.as_deref(),
                Utc::now(),
            )
            .await
            .map_err(|e| e.to_string())?;
        let Some(items) = fetched.items else {
            return Ok(((0, 0), Some("not modified".into())));
        };
        self.store_items(&items).await
    }

    async fn store_items(
        &self,
        items: &[sentri_core::Opportunity],
    ) -> Result<((i64, i64), Option<String>), String> {
        let mut new = 0;
        for item in items {
            let outcome = self
                .store()
                .upsert_opportunity(item)
                .await
                .map_err(|e| e.to_string())?;
            if outcome.is_new() {
                new += 1;
            }
        }
        Ok(((i64::try_from(items.len()).unwrap_or(i64::MAX), new), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn app(text: &str) -> Sentri {
        let config = crate::Config::parse(text, std::path::Path::new("test")).unwrap();
        let store = sentri_storage::Store::in_memory().await.unwrap();
        Sentri::with_store(config, store, true).unwrap()
    }

    #[tokio::test]
    async fn job_sources_follow_your_level_unless_they_set_one() {
        let sources = "[[sources]]\nname = \"a\"\nkind = \"himalayas\"\n\
            [[sources]]\nname = \"b\"\nkind = \"himalayas\"\ntarget = \"Senior\"\n\
            [[sources]]\nname = \"c\"\nkind = \"himalayas\"\n\
            url = \"https://himalayas.app/jobs/api/search?seniority=Manager\"\n";
        let app = app(&format!("[profile]\nlevel = \"junior\"\n{sources}")).await;
        let config = app.config();
        let mut targets = Vec::new();
        for s in &config.sources {
            targets.push(app.personal_spec(s).await.unwrap().target);
        }
        assert_eq!(
            targets,
            [Some("Entry-level".into()), Some("Senior".into()), None]
        );
    }

    #[tokio::test]
    async fn github_searches_wait_until_there_are_technologies() {
        let app =
            app("[[sources]]\nname = \"g\"\nkind = \"himalayas\"\nquery = \"@github\"\n").await;
        let report = app.collect(None).await.remove(0);
        assert_eq!(report.result, Ok((0, 0)));
        assert!(report.note.unwrap().contains("github sync"));
    }
}
