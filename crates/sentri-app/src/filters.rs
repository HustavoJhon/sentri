//! Feed filters kept between sessions (`ui.remember_filters`).
//!
//! What is kept: every filter and the sort. What is not: the search text
//! (a search is a moment, not a preference), the section and the values
//! the application fills in (home country, UTC offset, page size).

use sentri_core::FeedQuery;

use crate::{AppError, Sentri};

const KEY: &str = "feed_filters";

/// The part of `q` that is remembered.
pub fn remembered(q: &FeedQuery) -> FeedQuery {
    FeedQuery {
        view: sentri_core::FeedView::default(),
        text: None,
        home_country: None,
        utc_offset: 0,
        limit: None,
        ..q.clone()
    }
}

impl Sentri {
    /// Filters saved by the last session, if remembering is on and they can
    /// still be read. Unreadable values are ignored, never an error.
    pub async fn saved_feed_filters(&self) -> Option<FeedQuery> {
        if !self.config().ui.remember_filters {
            return None;
        }
        let json = self.store().meta(KEY).await.ok().flatten()?;
        serde_json::from_str(&json).ok()
    }

    /// Remembers the filters of `q` (see [`remembered`]); with
    /// `ui.remember_filters` off, forgets them.
    pub async fn save_feed_filters(&self, q: &FeedQuery) -> Result<(), AppError> {
        if !self.config().ui.remember_filters {
            self.store().delete_meta(KEY).await?;
            return Ok(());
        }
        let json = serde_json::to_string(&remembered(q))
            .map_err(|e| sentri_storage::StorageError::Invalid(format!("feed filters: {e}")))?;
        self.store().set_meta(KEY, &json).await?;
        Ok(())
    }
}
