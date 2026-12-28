//! Opportunity repository: insertion with cross-source deduplication,
//! updates and feed queries.

use chrono::{DateTime, Utc};
use futures_util::TryStreamExt;
use sentri_core::{
    DateRange, FeedItem, FeedQuery, FeedView, Flag, ItemStatus, Kind, Language, Opportunity,
    OpportunityId, PriceFilter, SortOrder,
};
use sqlx::{AssertSqlSafe, QueryBuilder, Row, Sqlite, SqliteConnection};

use crate::rows::{FEED_COLUMNS, FEED_FROM, cost_to_db, feed_item, salary_to_db, work_from_to_db};
use crate::time::{opt_to_db, to_db};
use crate::{StorageError, Store};

/// Result of storing an opportunity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Upsert {
    /// It was new.
    Inserted(OpportunityId),
    /// It already existed (same canonical URL or same source item) and the
    /// stored copy was completed with any newly known fields.
    Merged(OpportunityId),
}

impl Upsert {
    pub const fn id(self) -> OpportunityId {
        match self {
            Self::Inserted(id) | Self::Merged(id) => id,
        }
    }

    pub const fn is_new(self) -> bool {
        matches!(self, Self::Inserted(_))
    }
}

impl Store {
    /// Inserts an opportunity or merges it into an existing duplicate.
    pub async fn upsert_opportunity(&self, o: &Opportunity) -> Result<Upsert, StorageError> {
        let mut tx = self.write_tx().await?;
        let now = to_db(Utc::now());
        let existing = find_duplicate(&mut tx, o).await?;
        let outcome = if let Some(id) = existing {
            crate::layers::merge_sighting(&mut tx, id, o).await?;
            Upsert::Merged(OpportunityId(id))
        } else {
            let id = insert(&mut tx, o, now).await?;
            add_tags(&mut tx, id, &o.tags).await?;
            reindex(&mut tx, id).await?;
            crate::layers::save_detected(&mut tx, id, o).await?;
            Upsert::Inserted(OpportunityId(id))
        };
        let id = outcome.id().0;
        sqlx::query(
            "INSERT INTO opportunity_sightings
                 (opportunity_id, source_name, external_id, original_url, first_seen_at, last_seen_at)
             VALUES (?, ?, ?, ?, ?, ?)
             ON CONFLICT (opportunity_id, source_name)
             DO UPDATE SET last_seen_at = excluded.last_seen_at",
        )
        .bind(id)
        .bind(&o.source_name)
        .bind(&o.external_id)
        .bind(&o.original_url)
        .bind(now)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(outcome)
    }

    /// Replaces the detected data of an opportunity (e.g. after re-reading
    /// its page). Manual overrides still apply on top. URL identity,
    /// fingerprint and discovery date are kept.
    pub async fn update_opportunity(
        &self,
        id: OpportunityId,
        o: &Opportunity,
    ) -> Result<(), StorageError> {
        let mut tx = self.write_tx().await?;
        let current = crate::layers::load_detected(&mut tx, id.0).await?;
        let mut detected = o.clone();
        detected.fingerprint = current.fingerprint;
        detected.canonical_url = current.canonical_url;
        detected.discovered_at = current.discovered_at;
        crate::layers::save_detected(&mut tx, id.0, &detected).await?;
        crate::layers::recompute(&mut tx, id.0).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn get(&self, id: OpportunityId) -> Result<FeedItem, StorageError> {
        let sql = format!("SELECT {FEED_COLUMNS}{FEED_FROM} WHERE o.id = ?");
        let row = // Built only from crate constants; every value is bound.
        sqlx::query(AssertSqlSafe(sql))
            .bind(id.0)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StorageError::NotFound(id.0))?;
        feed_item(&row)
    }

    pub async fn find_by_fingerprint(
        &self,
        fingerprint: &str,
    ) -> Result<Option<FeedItem>, StorageError> {
        let sql = format!("SELECT {FEED_COLUMNS}{FEED_FROM} WHERE o.fingerprint = ?");
        // Built only from crate constants; every value is bound.
        sqlx::query(AssertSqlSafe(sql))
            .bind(fingerprint)
            .fetch_optional(&self.pool)
            .await?
            .as_ref()
            .map(feed_item)
            .transpose()
    }

    /// Returns the items matching `query`. Relevance ordering is applied by
    /// the caller, which owns the profile; here it falls back to newest first.
    pub async fn list(
        &self,
        query: &FeedQuery,
        now: DateTime<Utc>,
    ) -> Result<Vec<FeedItem>, StorageError> {
        let mut items = Vec::new();
        self.for_each_item(query, now, |item| items.push(item))
            .await?;
        Ok(items)
    }

    /// Calls `each` with every item [`Store::list`] would return, in the same
    /// order, while reading them: callers that keep only some items never
    /// hold every row at once.
    pub async fn for_each_item(
        &self,
        query: &FeedQuery,
        now: DateTime<Utc>,
        mut each: impl FnMut(FeedItem),
    ) -> Result<(), StorageError> {
        let mut qb =
            QueryBuilder::<Sqlite>::new(format!("SELECT {FEED_COLUMNS}{FEED_FROM} WHERE 1 = 1"));
        push_filters(&mut qb, query, now);
        push_order(&mut qb, query, now);
        // Languages, countries, regions and published candidate locations are
        // read in Rust (see `sentri_core::{geo, language}`), so the limit applies afterwards.
        let in_rust = query.filters_in_rust();
        if let Some(limit) = query.limit.filter(|_| !in_rust) {
            qb.push(" LIMIT ").push_bind(i64::from(limit));
        }
        let mut left = query.limit.map_or(usize::MAX, |limit| limit as usize);
        let mut rows = qb.build().fetch(&self.pool);
        while left > 0
            && let Some(row) = rows.try_next().await?
        {
            let item = feed_item(&row)?;
            if in_rust && !query.matches_text_and_place(&item.opportunity) {
                continue;
            }
            left -= 1;
            each(item);
        }
        Ok(())
    }

    /// How many items [`Store::list`] returns for `query` without a limit,
    /// counted by SQLite instead of reading the rows.
    pub async fn count_matching(
        &self,
        query: &FeedQuery,
        now: DateTime<Utc>,
    ) -> Result<usize, StorageError> {
        Ok(self
            .count_each(std::slice::from_ref(query), now)
            .await?
            .first()
            .copied()
            .unwrap_or_default())
    }

    /// [`Store::count_matching`] for several queries, all counted in a
    /// single pass over the table.
    pub async fn count_each(
        &self,
        queries: &[FeedQuery],
        now: DateTime<Utc>,
    ) -> Result<Vec<usize>, StorageError> {
        let mut counts = vec![0; queries.len()];
        // Places are read in Rust (see `list`): those are counted by listing.
        // A language alone needs only the text of each item, once for all.
        let (by_language, others): (Vec<_>, Vec<_>) = queries
            .iter()
            .enumerate()
            .partition(|(_, q)| q.required_language().is_some() && !q.filters_geography());
        self.count_by_language(&by_language, now, &mut counts)
            .await?;
        let (in_sql, in_rust): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|(_, q)| !q.filters_geography());
        if !in_sql.is_empty() {
            let mut qb = QueryBuilder::<Sqlite>::new("SELECT ");
            for (n, (_, query)) in in_sql.iter().enumerate() {
                if n > 0 {
                    qb.push(", ");
                }
                qb.push("COALESCE(SUM(CASE WHEN 1 = 1");
                push_filters(&mut qb, query, now);
                qb.push(" THEN 1 ELSE 0 END), 0)");
            }
            qb.push(FEED_FROM);
            let row = qb.build().fetch_one(&self.pool).await?;
            for (column, (slot, _)) in in_sql.iter().enumerate() {
                let n: i64 = row.try_get(column)?;
                counts[*slot] = usize::try_from(n).unwrap_or_default();
            }
        }
        for (slot, query) in in_rust {
            let unlimited = FeedQuery {
                limit: None,
                ..query.clone()
            };
            counts[slot] = self.list(&unlimited, now).await?.len();
        }
        Ok(counts)
    }

    /// Counts queries that ask for a language: one pass over the table, with
    /// the rest of each filter in SQL.
    async fn count_by_language(
        &self,
        queries: &[(usize, &FeedQuery)],
        now: DateTime<Utc>,
        counts: &mut [usize],
    ) -> Result<(), StorageError> {
        if queries.is_empty() {
            return Ok(());
        }
        let mut qb = QueryBuilder::<Sqlite>::new("SELECT o.title, o.summary");
        for (_, query) in queries {
            qb.push(", CASE WHEN 1 = 1");
            push_filters(&mut qb, query, now);
            qb.push(" THEN 1 ELSE 0 END");
        }
        qb.push(FEED_FROM);
        let mut rows = qb.build().fetch(&self.pool);
        while let Some(row) = rows.try_next().await? {
            // Detected once, and only for rows some query wants.
            let mut detected = None;
            for (column, (slot, query)) in queries.iter().enumerate() {
                if row.try_get::<i64, _>(column + 2)? == 0 {
                    continue;
                }
                let found = if let Some(found) = detected {
                    found
                } else {
                    let summary: Option<&str> = row.try_get("summary")?;
                    *detected.insert(Language::detect(row.try_get("title")?, summary))
                };
                counts[*slot] += usize::from(found.is_none() || found == query.required_language());
            }
        }
        Ok(())
    }

    /// Number of stored opportunities.
    pub async fn count(&self) -> Result<i64, StorageError> {
        Ok(sqlx::query_scalar("SELECT COUNT(*) FROM opportunities")
            .fetch_one(&self.pool)
            .await?)
    }
}

async fn find_duplicate(
    conn: &mut SqliteConnection,
    o: &Opportunity,
) -> Result<Option<i64>, StorageError> {
    let by_url: Option<i64> =
        sqlx::query_scalar("SELECT id FROM opportunities WHERE fingerprint = ?")
            .bind(&o.fingerprint)
            .fetch_optional(&mut *conn)
            .await?;
    if by_url.is_some() {
        return Ok(by_url);
    }
    if let Some(id) = find_same_story(conn, o).await? {
        return Ok(Some(id));
    }
    if let Some(id) = find_same_event(conn, o).await? {
        return Ok(Some(id));
    }
    let Some(external_id) = &o.external_id else {
        return Ok(None);
    };
    Ok(sqlx::query_scalar(
        "SELECT opportunity_id FROM opportunity_sightings WHERE source_name = ? AND external_id = ?",
    )
    .bind(&o.source_name)
    .bind(external_id)
    .fetch_optional(&mut *conn)
    .await?)
}

/// The same news story already stored from another feed: same normalized
/// headline, published within 48 hours.
async fn find_same_story(
    conn: &mut SqliteConnection,
    o: &Opportunity,
) -> Result<Option<i64>, StorageError> {
    if o.content != sentri_core::ContentKind::News {
        return Ok(None);
    }
    let Some(key) = sentri_core::classify::news_key(&o.title, o.source) else {
        return Ok(None);
    };
    let at = to_db(o.dates.published_at.unwrap_or(o.discovered_at));
    Ok(sqlx::query_scalar(
        "SELECT id FROM opportunities
         WHERE news_key = ? AND content_kind = 'news'
           AND ABS(COALESCE(published_at, discovered_at) - ?) <= 172800
         ORDER BY id LIMIT 1",
    )
    .bind(key)
    .bind(at)
    .fetch_optional(&mut *conn)
    .await?)
}

/// The same event already stored from another directory (dev.events, GDG,
/// hack0, Peruanos.dev…): same normalized title starting within 36 hours.
/// The window covers a date-only listing (midnight UTC) and a timed one.
async fn find_same_event(
    conn: &mut SqliteConnection,
    o: &Opportunity,
) -> Result<Option<i64>, StorageError> {
    if o.content == sentri_core::ContentKind::News {
        return Ok(None);
    }
    let (Some(start), Some(key)) = (
        o.dates.starts_at,
        sentri_core::classify::event_key(&o.title),
    ) else {
        return Ok(None);
    };
    let start = to_db(start);
    let window = 36 * 3600;
    let candidates: Vec<(i64, String)> = sqlx::query_as(
        "SELECT id, title FROM opportunities
         WHERE content_kind != 'news' AND starts_at BETWEEN ? AND ?
         ORDER BY id",
    )
    .bind(start - window)
    .bind(start + window)
    .fetch_all(&mut *conn)
    .await?;
    Ok(candidates
        .into_iter()
        .find(|(_, title)| sentri_core::classify::event_key(title).as_deref() == Some(&key))
        .map(|(id, _)| id))
}

async fn insert(
    conn: &mut SqliteConnection,
    o: &Opportunity,
    now: i64,
) -> Result<i64, StorageError> {
    let (cost_kind, cost_detail) = cost_to_db(&o.cost);
    let salary = salary_to_db(o.salary.as_ref());
    let id = sqlx::query_scalar(
        "INSERT INTO opportunities (
            fingerprint, canonical_url, original_url, source_kind, source_name, external_id,
            title, summary, image_url, category, location, country, modality, published_at,
            starts_at, ends_at, deadline, cost_kind, cost_detail, requirements, eligibility,
            certificate, prizes, benefits, travel_covered, accommodation_covered,
            discovered_at, updated_at, author_name, author_handle, author_url, author_avatar,
            content_kind, stance, news_key, work_from, salary_min, salary_max, salary_currency,
            salary_period)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?,
                 ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         RETURNING id",
    )
    .bind(&o.fingerprint)
    .bind(&o.canonical_url)
    .bind(&o.original_url)
    .bind(o.source.as_str())
    .bind(&o.source_name)
    .bind(&o.external_id)
    .bind(&o.title)
    .bind(&o.summary)
    .bind(&o.image_url)
    .bind(o.category.as_str())
    .bind(&o.location)
    .bind(&o.country)
    .bind(o.modality.as_str())
    .bind(opt_to_db(o.dates.published_at))
    .bind(opt_to_db(o.dates.starts_at))
    .bind(opt_to_db(o.dates.ends_at))
    .bind(opt_to_db(o.dates.deadline))
    .bind(cost_kind)
    .bind(cost_detail)
    .bind(&o.requirements)
    .bind(o.eligibility.as_str())
    .bind(o.perks.certificate)
    .bind(&o.perks.prizes)
    .bind(&o.perks.benefits)
    .bind(o.perks.travel_covered)
    .bind(o.perks.accommodation_covered)
    .bind(to_db(o.discovered_at))
    .bind(now)
    .bind(&o.author.name)
    .bind(&o.author.handle)
    .bind(&o.author.profile_url)
    .bind(&o.author.avatar_url)
    .bind(o.content.as_str())
    .bind(o.stance.map(sentri_core::Stance::as_str))
    .bind(
        (o.content == sentri_core::ContentKind::News)
            .then(|| sentri_core::classify::news_key(&o.title, o.source))
            .flatten(),
    )
    .bind(work_from_to_db(&o.work_from))
    .bind(salary.0)
    .bind(salary.1)
    .bind(salary.2)
    .bind(salary.3)
    .fetch_one(&mut *conn)
    .await?;
    Ok(id)
}

/// Writes effective values (detected + overrides) into the row and tags.
pub(crate) async fn write_effective(
    conn: &mut SqliteConnection,
    id: i64,
    o: &Opportunity,
) -> Result<(), StorageError> {
    let (cost_kind, cost_detail) = cost_to_db(&o.cost);
    let salary = salary_to_db(o.salary.as_ref());
    let result = sqlx::query(
        "UPDATE opportunities SET
            title = ?, summary = ?, image_url = ?, category = ?, location = ?, country = ?,
            modality = ?, published_at = ?, starts_at = ?, ends_at = ?, deadline = ?,
            cost_kind = ?, cost_detail = ?, requirements = ?, eligibility = ?,
            certificate = ?, prizes = ?, benefits = ?, travel_covered = ?,
            accommodation_covered = ?, author_name = ?, author_handle = ?, author_url = ?,
            author_avatar = ?, content_kind = ?, stance = ?, source_kind = ?, original_url = ?,
            work_from = ?, salary_min = ?, salary_max = ?, salary_currency = ?, salary_period = ?,
            updated_at = ?
         WHERE id = ?",
    )
    .bind(&o.title)
    .bind(&o.summary)
    .bind(&o.image_url)
    .bind(o.category.as_str())
    .bind(&o.location)
    .bind(&o.country)
    .bind(o.modality.as_str())
    .bind(opt_to_db(o.dates.published_at))
    .bind(opt_to_db(o.dates.starts_at))
    .bind(opt_to_db(o.dates.ends_at))
    .bind(opt_to_db(o.dates.deadline))
    .bind(cost_kind)
    .bind(cost_detail)
    .bind(&o.requirements)
    .bind(o.eligibility.as_str())
    .bind(o.perks.certificate)
    .bind(&o.perks.prizes)
    .bind(&o.perks.benefits)
    .bind(o.perks.travel_covered)
    .bind(o.perks.accommodation_covered)
    .bind(&o.author.name)
    .bind(&o.author.handle)
    .bind(&o.author.profile_url)
    .bind(&o.author.avatar_url)
    .bind(o.content.as_str())
    .bind(o.stance.map(sentri_core::Stance::as_str))
    .bind(o.source.as_str())
    .bind(&o.original_url)
    .bind(work_from_to_db(&o.work_from))
    .bind(salary.0)
    .bind(salary.1)
    .bind(salary.2)
    .bind(salary.3)
    .bind(to_db(Utc::now()))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    if result.rows_affected() == 0 {
        return Err(StorageError::NotFound(id));
    }
    // Only what changed: collection rewrites the same tags on every run, and
    // a change means re-indexing the item for search.
    let current: Vec<String> =
        sqlx::query_scalar("SELECT tag FROM opportunity_tags WHERE opportunity_id = ?")
            .bind(id)
            .fetch_all(&mut *conn)
            .await?;
    for gone in current.iter().filter(|t| !o.tags.contains(t)) {
        sqlx::query("DELETE FROM opportunity_tags WHERE opportunity_id = ? AND tag = ?")
            .bind(id)
            .bind(gone)
            .execute(&mut *conn)
            .await?;
    }
    let added: Vec<String> = o
        .tags
        .iter()
        .filter(|t| !current.contains(t))
        .cloned()
        .collect();
    add_tags(conn, id, &added).await?;
    if !added.is_empty() || current.iter().any(|t| !o.tags.contains(t)) {
        reindex(conn, id).await?;
    }
    Ok(())
}

/// Writes an item's row of the search index (migration 0008): new items,
/// once their tags are stored, and tag changes. Later changes to the row
/// itself are indexed by triggers.
async fn reindex(conn: &mut SqliteConnection, id: i64) -> Result<(), StorageError> {
    sqlx::query(
        "INSERT OR REPLACE INTO opportunity_search
             (rowid, title, body, org, place, category, tags, source)
         SELECT o.id, o.title,
                COALESCE(o.summary, '') || ' ' || COALESCE(o.requirements, ''),
                COALESCE(o.author_name, '') || ' ' || COALESCE(o.author_handle, ''),
                COALESCE(o.location, '') || ' ' || COALESCE(o.country, '') || ' ' || COALESCE(o.work_from, ''),
                o.category || ' ' || o.content_kind,
                (SELECT GROUP_CONCAT(t.tag, ' ') FROM opportunity_tags t WHERE t.opportunity_id = o.id),
                o.source_name || ' ' || o.source_kind
         FROM opportunities o WHERE o.id = ?",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn add_tags(
    conn: &mut SqliteConnection,
    id: i64,
    tags: &[String],
) -> Result<(), StorageError> {
    for tag in tags {
        sqlx::query("INSERT OR IGNORE INTO opportunity_tags (opportunity_id, tag) VALUES (?, ?)")
            .bind(id)
            .bind(tag)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Column backing each interaction flag. Fixed strings, never user input.
const fn flag_column(flag: Flag) -> &'static str {
    match flag {
        Flag::Liked => "i.liked",
        Flag::Saved => "i.saved",
        Flag::Dismissed => "i.dismissed",
        Flag::Interesting => "i.interesting",
        Flag::Applied => "i.applied",
        Flag::Enrolled => "i.enrolled",
        Flag::Completed => "i.completed",
    }
}

/// Escapes `%`, `_` and `\` for a `LIKE ... ESCAPE '\'` pattern.
fn like_pattern(word: &str) -> String {
    let mut out = String::with_capacity(word.len() + 2);
    out.push('%');
    for ch in word.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('%');
    out
}

fn push_in<T>(
    qb: &mut QueryBuilder<Sqlite>,
    column: &str,
    values: impl IntoIterator<Item = T>,
    to_str: impl Fn(T) -> &'static str,
) {
    qb.push(format!(" AND {column} IN ("));
    let mut separated = qb.separated(", ");
    for value in values {
        separated.push_bind(to_str(value));
    }
    qb.push(")");
}

fn push_filters(qb: &mut QueryBuilder<Sqlite>, q: &FeedQuery, now: DateTime<Utc>) {
    let view = q.view;
    if q.hides_dismissed() {
        qb.push(" AND COALESCE(i.dismissed, 0) = 0");
    }
    if let Some(flag) = view.required_flag() {
        qb.push(format!(" AND {} = 1", flag_column(flag)));
    }
    if let Some(content) = view.content() {
        qb.push(" AND o.content_kind = ")
            .push_bind(content.as_str());
    }
    if view == FeedView::History {
        qb.push(" AND i.last_viewed_at IS NOT NULL");
    }
    if view == FeedView::Travel {
        qb.push(" AND (o.travel_covered = 1 OR o.accommodation_covered = 1)");
    }
    if let Some(categories) = view.categories() {
        push_in(
            qb,
            "o.category",
            categories.iter().copied(),
            sentri_core::Category::as_str,
        );
    }
    if !q.categories.is_empty() {
        push_in(qb, "o.category", q.categories.iter().copied(), |c| {
            c.as_str()
        });
    }
    if !q.sources.is_empty() {
        push_in(qb, "o.source_kind", q.sources.iter().copied(), |s| {
            s.as_str()
        });
    }
    if !q.modalities.is_empty() {
        push_in(qb, "o.modality", q.modalities.iter().copied(), |m| {
            m.as_str()
        });
    }
    // Full-text search and technologies (migration 0008); every value is
    // quoted and bound.
    if let Some(expr) = q.fts5() {
        qb.push(
            " AND o.id IN (SELECT rowid FROM opportunity_search WHERE opportunity_search MATCH ",
        )
        .push_bind(expr)
        .push(")");
    }
    if let Some(location) = q.location.as_deref().filter(|l| !l.trim().is_empty()) {
        let pattern = like_pattern(location.trim());
        qb.push(" AND (COALESCE(o.location, '') LIKE ")
            .push_bind(pattern.clone())
            .push(" ESCAPE '\\' OR COALESCE(o.country, '') LIKE ")
            .push_bind(pattern)
            .push(" ESCAPE '\\')");
    }
    push_status_source_date(qb, q, now);
    match q.price {
        Some(PriceFilter::Free) => {
            qb.push(" AND o.cost_kind IN ('free', 'free_with_paid_certificate')");
        }
        Some(PriceFilter::Paid) => {
            qb.push(" AND o.cost_kind = 'paid'");
        }
        None => {}
    }
    if q.with_certificate {
        qb.push(" AND o.certificate = 1");
    }
    if q.with_prizes {
        qb.push(" AND o.prizes IS NOT NULL");
    }
    if q.with_travel {
        qb.push(" AND (o.travel_covered = 1 OR o.accommodation_covered = 1)");
    }
    push_worldwide(qb, q);
    if q.open_to_country {
        // Candidates; `FeedQuery::geo_matches` decides the unknown ones.
        qb.push(" AND (o.eligibility = 'open' OR (o.eligibility = 'unknown' AND o.work_from IS NOT NULL))");
    }
    if let Some(before) = q.deadline_before {
        qb.push(" AND o.deadline <= ").push_bind(to_db(before));
    }
    if q.only_upcoming {
        // All-day deadlines (midnight UTC) stay open until the end of the day.
        qb.push(" AND (COALESCE(o.deadline, o.starts_at) IS NULL OR COALESCE(o.deadline, o.starts_at) >= ")
            .push_bind(to_db(now))
            .push(" OR (o.deadline IS NOT NULL AND o.deadline % 86400 = 0 AND o.deadline + 86400 >= ")
            .push_bind(to_db(now))
            .push("))");
    }
    if q.only_past {
        qb.push(" AND COALESCE(o.deadline, o.starts_at) IS NOT NULL AND COALESCE(o.deadline, o.starts_at) < ")
            .push_bind(to_db(now))
            .push(" AND NOT (o.deadline IS NOT NULL AND o.deadline % 86400 = 0 AND o.deadline + 86400 >= ")
            .push_bind(to_db(now))
            .push(")");
    }
}

/// Candidates for "open to anyone" (see the comment inside).
fn push_worldwide(qb: &mut QueryBuilder<Sqlite>, q: &FeedQuery) {
    if !q.worldwide {
        return;
    }
    // Candidates: the place or where candidates may work from names one of
    // the "anywhere" words (LIKE ignores ASCII case); `FeedQuery::geo_matches`
    // confirms them as whole words.
    qb.push(" AND (");
    let mut any = qb.separated(" OR ");
    for term in sentri_core::geo::WORLDWIDE {
        let pattern = like_pattern(term);
        any.push("COALESCE(o.work_from, '') LIKE ")
            .push_bind_unseparated(pattern.clone())
            .push_unseparated(" ESCAPE '\\'");
        any.push("COALESCE(o.location, '') LIKE ")
            .push_bind_unseparated(pattern)
            .push_unseparated(" ESCAPE '\\'");
    }
    qb.push(")");
}

/// Filters added by the filter panel: kind, status, source and date.
fn push_status_source_date(qb: &mut QueryBuilder<Sqlite>, q: &FeedQuery, now: DateTime<Utc>) {
    if !q.kinds.is_empty() {
        qb.push(" AND (");
        for (n, kind) in q.kinds.iter().enumerate() {
            if n > 0 {
                qb.push(" OR ");
            }
            if *kind == Kind::News {
                qb.push("o.content_kind = 'news'");
            } else {
                qb.push("(o.content_kind != 'news' AND o.category IN (");
                let mut categories = qb.separated(", ");
                for category in kind.categories() {
                    categories.push_bind(category.as_str());
                }
                qb.push("))");
            }
        }
        qb.push(")");
    }
    if !q.statuses.is_empty() {
        let mut any = qb.separated(" OR ");
        any.push_unseparated(" AND (");
        for status in &q.statuses {
            any.push(status_condition(*status));
        }
        any.push_unseparated(")");
    }
    if !q.source_names.is_empty() {
        // Any source the item was seen in, not only the first one.
        qb.push(" AND EXISTS (SELECT 1 FROM opportunity_sightings s WHERE s.opportunity_id = o.id AND s.source_name IN (");
        let mut names = qb.separated(", ");
        for name in &q.source_names {
            names.push_bind(name.clone());
        }
        qb.push("))");
    }
    if let Some(date) = q.date {
        push_date(qb, &date.range(now, q.utc_offset));
    }
}

/// SQL condition for one status. Fixed strings, never user input.
const fn status_condition(status: ItemStatus) -> &'static str {
    match status {
        ItemStatus::New => "i.last_viewed_at IS NULL",
        ItemStatus::Read => "i.last_viewed_at IS NOT NULL",
        ItemStatus::Saved => "COALESCE(i.saved, 0) = 1",
        ItemStatus::Favorite => "COALESCE(i.liked, 0) = 1",
        ItemStatus::Dismissed => "COALESCE(i.dismissed, 0) = 1",
        ItemStatus::Applied => "COALESCE(i.applied, 0) = 1",
        ItemStatus::Scheduled => {
            "EXISTS (SELECT 1 FROM calendar_entries c WHERE c.opportunity_id = o.id)"
        }
    }
}

/// Items with a date in `range`: an event that starts in it or is still
/// running when it begins, a deadline in it or, for news, publication in it.
/// Date-only values (midnight UTC) are compared by day.
fn push_date(qb: &mut QueryBuilder<Sqlite>, range: &DateRange) {
    // Far enough for "no end" and still an exact integer.
    let open_end = i64::MAX / 2;
    let (from, to) = (
        to_db(range.instants.0),
        range.instants.1.map_or(open_end, to_db),
    );
    let (day_from, day_to) = (to_db(range.days.0), range.days.1.map_or(open_end, to_db));
    let within = |qb: &mut QueryBuilder<Sqlite>, column: &str| {
        qb.push(format!("(CASE WHEN {column} % 86400 = 0 THEN {column} >= "))
            .push_bind(day_from)
            .push(format!(" AND {column} < "))
            .push_bind(day_to)
            .push(format!(" ELSE {column} >= "))
            .push_bind(from)
            .push(format!(" AND {column} < "))
            .push_bind(to)
            .push(" END)");
    };
    qb.push(" AND (");
    within(qb, "o.starts_at");
    qb.push(" OR (o.starts_at < ")
        .push_bind(from)
        .push(" AND o.ends_at >= ")
        .push_bind(from)
        .push(") OR ");
    within(qb, "o.deadline");
    qb.push(" OR (o.content_kind = 'news' AND ");
    within(qb, "COALESCE(o.published_at, o.discovered_at)");
    qb.push("))");
}

fn push_order(qb: &mut QueryBuilder<Sqlite>, q: &FeedQuery, now: DateTime<Utc>) {
    let order = match (q.view, q.sort) {
        (FeedView::History, _) => " ORDER BY i.last_viewed_at DESC, o.id DESC",
        (_, SortOrder::Deadline) => {
            " ORDER BY o.deadline IS NULL, o.deadline ASC, o.discovered_at DESC, o.id DESC"
        }
        (_, SortOrder::Soonest) => {
            // The next date still ahead: start or deadline, whichever comes
            // first. Past and undated items go last.
            let now = to_db(now);
            let next_date = |qb: &mut QueryBuilder<Sqlite>| {
                qb.push("CASE WHEN o.starts_at >= ")
                    .push_bind(now)
                    .push(" AND o.deadline >= ")
                    .push_bind(now)
                    .push(" THEN MIN(o.starts_at, o.deadline) WHEN o.starts_at >= ")
                    .push_bind(now)
                    .push(" THEN o.starts_at WHEN o.deadline >= ")
                    .push_bind(now)
                    .push(" THEN o.deadline END");
            };
            qb.push(" ORDER BY ");
            next_date(qb);
            qb.push(" IS NULL, ");
            next_date(qb);
            qb.push(" ASC, o.discovered_at DESC, o.id DESC");
            return;
        }
        // News is ordered by publication; opportunities by discovery.
        (FeedView::News, _) => {
            " ORDER BY COALESCE(o.published_at, o.discovered_at) DESC, o.id DESC"
        }
        (_, SortOrder::Category) => " ORDER BY o.category ASC, o.discovered_at DESC, o.id DESC",
        (_, SortOrder::Source) => {
            " ORDER BY o.source_name COLLATE NOCASE ASC, o.discovered_at DESC, o.id DESC"
        }
        (
            _,
            SortOrder::Newest
            | SortOrder::Relevance
            | SortOrder::Interests
            | SortOrder::Location
            | SortOrder::Technology
            | SortOrder::Trending,
        ) => " ORDER BY o.discovered_at DESC, o.id DESC",
    };
    qb.push(order);
}

#[cfg(test)]
mod tests {
    use super::like_pattern;

    #[test]
    fn escapes_like_wildcards() {
        assert_eq!(like_pattern("50%_off\\"), "%50\\%\\_off\\\\%");
    }
}
