//! Connector abstraction.
//!
//! Connectors form a closed set (an enum): adding one means adding a variant,
//! which keeps dispatch simple and avoids boxed async traits.

use chrono::{DateTime, Duration, Utc};
use sentri_core::{Category, ContentKind, Opportunity, SourceKind, Stance, classify};
use thiserror::Error;

use crate::SafeClient;
use crate::devevents::DevEvents;
use crate::devpost::Devpost;
use crate::gdg::Gdg;
use crate::getonboard::GetOnBoard;
use crate::github::GitHub;
use crate::hack0::Hack0;
use crate::hackernews::HackerNews;
use crate::himalayas::Himalayas;
use crate::http::FetchError;
use crate::http::Validators;
use crate::ical::Calendar;
use crate::kaggle::Kaggle;
use crate::peruanos::Peruanos;
use crate::platzi::Platzi;
use crate::remotive::Remotive;
use crate::rss::Feed;

/// Everything a connector needs, independent of the configuration format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSpec {
    pub name: String,
    pub kind: SourceKind,
    pub url: Option<String>,
    pub query: Option<String>,
    /// Connector-specific target (e.g. GitHub `issues` or `repositories`).
    pub target: Option<String>,
    /// Category used when the item does not reveal one.
    pub category: Option<Category>,
    pub tags: Vec<String>,
    pub max_items: usize,
    /// Items published longer ago than this are skipped.
    pub max_age_days: Option<u32>,
    /// Only items whose title has one of these words or phrases (empty:
    /// every item).
    pub title_keywords: Vec<String>,
    /// Secret token, already read from the environment. Never logged.
    pub token: Option<String>,
    /// Whether the source publishes opportunities or news.
    pub content: ContentKind,
    /// Default stance for news (e.g. `Official` for a company blog).
    pub stance: Option<Stance>,
}

#[derive(Debug, Error)]
pub enum SourceError {
    #[error("{0}")]
    Fetch(#[from] FetchError),
    #[error("cannot parse response: {0}")]
    Parse(String),
    #[error("source misconfigured: {0}")]
    Config(String),
    #[error("{0} is not supported as an automatic source (see docs/sources.md)")]
    Unsupported(SourceKind),
    #[error(
        "{0} has no authorized way to read listings automatically yet, so SENTRI does not \
         collect from it (pending authorization, see docs/sources.md); add its links with \
         `sentri add URL`"
    )]
    PendingAuthorization(SourceKind),
}

/// Result of an incremental fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incremental {
    /// `None` when the source confirmed nothing changed (HTTP 304).
    pub items: Option<Vec<Opportunity>>,
    /// Validators to send next time.
    pub validators: Validators,
}

/// A configured, ready-to-run connector.
#[derive(Debug, Clone)]
pub enum Connector {
    Feed(Feed),
    GitHub(GitHub),
    HackerNews(HackerNews),
    Calendar(Calendar),
    Gdg(Gdg),
    Devpost(Devpost),
    Kaggle(Kaggle),
    Peruanos(Peruanos),
    Hack0(Hack0),
    DevEvents(DevEvents),
    Platzi(Platzi),
    GetOnBoard(GetOnBoard),
    Remotive(Remotive),
    Himalayas(Himalayas),
}

impl Connector {
    /// Builds the connector for `spec`, validating its configuration.
    pub fn from_spec(spec: SourceSpec) -> Result<Self, SourceError> {
        match spec.kind {
            // Platforms that publish standard feeds use the feed connector.
            SourceKind::Rss
            | SourceKind::GoogleNews
            | SourceKind::Mastodon
            | SourceKind::Bluesky
            | SourceKind::YouTube => Feed::new(spec).map(Self::Feed),
            SourceKind::GitHub => GitHub::new(spec).map(Self::GitHub),
            SourceKind::HackerNews => HackerNews::new(spec).map(Self::HackerNews),
            SourceKind::Gdg => Gdg::new(spec).map(Self::Gdg),
            SourceKind::Devpost => Devpost::new(spec).map(Self::Devpost),
            SourceKind::Kaggle => Kaggle::new(spec).map(Self::Kaggle),
            SourceKind::Peruanos => Peruanos::new(spec).map(Self::Peruanos),
            SourceKind::Hack0 => Hack0::new(spec).map(Self::Hack0),
            SourceKind::DevEvents => DevEvents::new(spec).map(Self::DevEvents),
            SourceKind::Platzi => Platzi::new(spec).map(Self::Platzi),
            SourceKind::GetOnBoard => GetOnBoard::new(spec).map(Self::GetOnBoard),
            SourceKind::Remotive => Remotive::new(spec).map(Self::Remotive),
            SourceKind::Himalayas => Himalayas::new(spec).map(Self::Himalayas),
            // Calendar feeds (`.ics`, `webcal://`).
            SourceKind::ICal | SourceKind::Luma | SourceKind::Meetup => {
                Calendar::new(spec).map(Self::Calendar)
            }
            pending if pending.pending_authorization() => {
                Err(SourceError::PendingAuthorization(pending))
            }
            other => Err(SourceError::Unsupported(other)),
        }
    }

    pub fn spec(&self) -> &SourceSpec {
        match self {
            Self::Feed(c) => &c.spec,
            Self::GitHub(c) => &c.spec,
            Self::HackerNews(c) => &c.spec,
            Self::Calendar(c) => &c.spec,
            Self::Gdg(c) => &c.spec,
            Self::Devpost(c) => &c.spec,
            Self::Kaggle(c) => &c.spec,
            Self::Peruanos(c) => &c.spec,
            Self::Hack0(c) => &c.spec,
            Self::DevEvents(c) => &c.spec,
            Self::Platzi(c) => &c.spec,
            Self::GetOnBoard(c) => &c.spec,
            Self::Remotive(c) => &c.spec,
            Self::Himalayas(c) => &c.spec,
        }
    }

    /// Like [`fetch`](Self::fetch), but sends cache validators where the
    /// source supports them (RSS/Atom and iCal feeds).
    pub async fn fetch_incremental(
        &self,
        http: &SafeClient,
        now: DateTime<Utc>,
        validators: &Validators,
    ) -> Result<Incremental, SourceError> {
        let fetched = match self {
            Self::Feed(c) => c.fetch_conditional(http, now, validators).await,
            Self::Calendar(c) => c.fetch_conditional(http, now, validators).await,
            Self::Peruanos(c) => {
                let (items, validators) = c.fetch_conditional(http, now, validators).await?;
                return Ok(Incremental {
                    items: Some(self.finish_all(items, now)),
                    validators,
                });
            }
            Self::Hack0(c) => {
                let (items, validators) = c.fetch_conditional(http, now, validators).await?;
                return Ok(Incremental {
                    items: Some(self.finish_all(items, now)),
                    validators,
                });
            }
            Self::DevEvents(c) => {
                let (items, validators) = c.fetch_conditional(http, now, validators).await?;
                return Ok(Incremental {
                    items: Some(self.finish_all(items, now)),
                    validators,
                });
            }
            _ => {
                return Ok(Incremental {
                    items: Some(self.fetch(http, now).await?),
                    validators: Validators::default(),
                });
            }
        };
        match fetched {
            Ok((items, validators)) => Ok(Incremental {
                items: Some(self.finish_all(items, now)),
                validators,
            }),
            Err(SourceError::Fetch(FetchError::NotModified)) => Ok(Incremental {
                items: None,
                validators: validators.clone(),
            }),
            Err(e) => Err(e),
        }
    }

    fn finish_all(&self, items: Vec<Opportunity>, now: DateTime<Utc>) -> Vec<Opportunity> {
        let spec = self.spec();
        items
            .into_iter()
            .filter(|o| recent(o, spec.max_age_days, now))
            .filter(|o| title_matches(&o.title, &spec.title_keywords))
            .take(spec.max_items)
            .map(|o| finish(o, spec))
            .collect()
    }

    /// Downloads and normalizes items. Items are sanitized and capped at
    /// `max_items`.
    pub async fn fetch(
        &self,
        http: &SafeClient,
        now: DateTime<Utc>,
    ) -> Result<Vec<Opportunity>, SourceError> {
        let items = match self {
            Self::Feed(c) => c.fetch(http, now).await?,
            Self::GitHub(c) => c.fetch(http, now).await?,
            Self::HackerNews(c) => c.fetch(http, now).await?,
            Self::Calendar(c) => c.fetch(http, now).await?,
            Self::Gdg(c) => c.fetch(http, now).await?,
            Self::Devpost(c) => c.fetch(http, now).await?,
            Self::Kaggle(c) => c.fetch(http, now).await?,
            Self::Peruanos(c) => c.fetch(http, now).await?,
            Self::Hack0(c) => c.fetch(http, now).await?,
            Self::DevEvents(c) => c.fetch(http, now).await?,
            Self::Platzi(c) => c.fetch(http, now).await?,
            Self::GetOnBoard(c) => c.fetch(http, now).await?,
            Self::Remotive(c) => c.fetch(http, now).await?,
            Self::Himalayas(c) => c.fetch(http, now).await?,
        };
        Ok(self.finish_all(items, now))
    }
}

/// Whether an item is within `max_age_days`. Undated items are kept.
fn recent(o: &Opportunity, max_age_days: Option<u32>, now: DateTime<Utc>) -> bool {
    match (max_age_days, o.dates.published_at) {
        (Some(days), Some(published)) => now - published <= Duration::days(days.into()),
        _ => true,
    }
}

/// Whether a title has one of `keywords` as whole words, ignoring case.
fn title_matches(title: &str, keywords: &[String]) -> bool {
    let title = title.to_lowercase();
    keywords.is_empty()
        || keywords
            .iter()
            .any(|k| sentri_core::profile::contains_term(&title, &k.trim().to_lowercase()))
}

/// Applies source defaults and classification, then sanitizes.
fn finish(mut o: Opportunity, spec: &SourceSpec) -> Opportunity {
    o.tags.extend(spec.tags.iter().cloned());
    if spec.content == ContentKind::News {
        classify::enrich_news(&mut o, spec.stance);
        return o.sanitized();
    }
    classify::enrich(&mut o);
    if o.category == Category::Other
        && let Some(category) = spec.category
    {
        o.category = category;
    }
    o.sanitized()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentri_core::CanonicalUrl;

    fn spec(kind: SourceKind) -> SourceSpec {
        SourceSpec {
            name: kind.as_str().into(),
            kind,
            url: None,
            query: Some("rust".into()),
            target: None,
            category: None,
            tags: Vec::new(),
            max_items: 10,
            max_age_days: None,
            title_keywords: Vec::new(),
            token: None,
            content: ContentKind::Opportunity,
            stance: None,
        }
    }

    #[test]
    fn old_items_are_skipped_only_when_asked() {
        let now = Utc::now();
        let url = CanonicalUrl::parse("https://a.example/x").unwrap();
        let mut o = Opportunity::new(SourceKind::Rss, "a", "https://a.example/x", &url, "x", now);
        assert!(recent(&o, Some(30), now), "undated");
        o.dates.published_at = Some(now - Duration::days(31));
        assert!(!recent(&o, Some(30), now));
        assert!(recent(&o, Some(31), now));
        assert!(recent(&o, None, now));
    }

    #[test]
    fn title_keywords_keep_only_matching_items() {
        let words = ["gratis".to_owned(), " Platzi Day ".to_owned()];
        assert!(title_matches("Todos los cursos GRATIS hasta hoy", &words));
        assert!(title_matches("Vuelve Platzi Day", &words));
        assert!(!title_matches("Agratis", &words), "whole words");
        assert!(!title_matches("Qué pasó con la IA", &words));
        assert!(title_matches("Qué pasó con la IA", &[]));
    }

    #[test]
    fn platforms_without_authorized_access_never_get_a_connector() {
        for kind in SourceKind::ALL
            .into_iter()
            .filter(|k| k.pending_authorization())
        {
            let error = Connector::from_spec(spec(kind)).unwrap_err();
            assert!(
                matches!(error, SourceError::PendingAuthorization(k) if k == kind),
                "{kind:?}"
            );
            let message = error.to_string();
            assert!(message.contains("pending authorization"), "{message}");
            assert!(message.contains("sentri add URL"), "{message}");
        }
    }

    #[test]
    fn existing_connectors_still_build_from_their_defaults() {
        for kind in [
            SourceKind::GetOnBoard,
            SourceKind::Remotive,
            SourceKind::Himalayas,
            SourceKind::Peruanos,
            SourceKind::HackerNews,
        ] {
            let spec = SourceSpec {
                query: (kind == SourceKind::HackerNews).then(|| "rust".into()),
                ..spec(kind)
            };
            assert!(Connector::from_spec(spec).is_ok(), "{kind:?}");
        }
        assert!(matches!(
            Connector::from_spec(spec(SourceKind::Reddit)),
            Err(SourceError::Unsupported(SourceKind::Reddit))
        ));
    }
}
