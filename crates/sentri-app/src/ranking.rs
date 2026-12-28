//! Orders feed items by relevance and attaches the explanation.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use chrono::{DateTime, Utc};
use sentri_core::{
    Affinity, Discovery, FeedItem, FeedQuery, Profile, Relevance, Scorer, SortOrder, Weights,
};

/// A feed item with its relevance and the reasons behind it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ranked {
    pub item: FeedItem,
    pub relevance: Relevance,
    /// Stars gained this week, for projects in GitHub Trending.
    pub stars_week: Option<u64>,
}

/// Stars gained this week by lowercase repository URL.
pub type WeekStars = std::collections::HashMap<String, u64>;

/// Scores every item, applies `min_score`, sorts (when the query asks for
/// relevance) and truncates to `limit`.
///
/// Low scores only move items down; they are never dropped unless the user
/// explicitly set `min_score`.
pub fn rank(
    items: Vec<FeedItem>,
    query: &FeedQuery,
    profile: &Profile,
    discovery: &Discovery,
    weights: &Weights,
    affinity: &Affinity,
    now: DateTime<Utc>,
) -> Vec<Ranked> {
    let mut ranker = Ranker::new(
        query,
        &Scorer {
            profile,
            discovery,
            weights,
            affinity,
            stack: None,
            now,
        },
    );
    for item in items {
        ranker.push(item);
    }
    ranker.finish()
}

/// [`rank`] one item at a time, keeping only what the result can hold: with
/// a limit, the best `limit` items so far (ties keep arrival order, as a
/// stable sort would), so memory does not grow with the candidates.
#[derive(Debug)]
pub struct Ranker<'a> {
    scorer: sentri_core::scoring::Prepared<'a>,
    min_score: Option<i32>,
    /// Only items matching your projects or interests (Recommended).
    personal_only: bool,
    sort: SortOrder,
    /// Ordered by a score (relevance, interests, location), not by arrival.
    by_relevance: bool,
    limit: Option<usize>,
    /// Arrival order of the next item; also how many items passed
    /// `min_score` so far.
    seq: usize,
    /// Relevance order with a limit: the worst kept item on top.
    best: BinaryHeap<Reverse<Kept>>,
    /// Otherwise, items in arrival order.
    all: Vec<Kept>,
    week: WeekStars,
}

impl<'a> Ranker<'a> {
    pub fn new(query: &FeedQuery, scorer: &Scorer<'a>) -> Self {
        Self {
            scorer: scorer.prepare(),
            min_score: query.min_score,
            personal_only: query.view.personal_only(),
            sort: query.sort,
            by_relevance: query.sort.by_score(),
            limit: query.limit.map(|limit| limit as usize),
            seq: 0,
            best: BinaryHeap::new(),
            all: Vec::new(),
            week: WeekStars::new(),
        }
    }

    #[must_use]
    pub fn with_week_stars(mut self, week: WeekStars) -> Self {
        self.week = week;
        self
    }

    pub fn push(&mut self, item: FeedItem) {
        let (relevance, parts) = self.scorer.score_parts(&item.opportunity);
        if self.min_score.is_some_and(|min| relevance.score < min)
            || (self.personal_only && !relevance.personal)
        {
            return;
        }
        let stars_week = if self.week.is_empty() {
            None
        } else {
            let url = item.opportunity.canonical_url.as_str().to_lowercase();
            self.week.get(&url).copied()
        };
        let key = match self.sort {
            // Not trending goes after any gain, even zero.
            SortOrder::Trending => stars_week.map_or(-1, |n| i32::try_from(n).unwrap_or(i32::MAX)),
            SortOrder::Interests => parts.interests,
            SortOrder::Location => parts.location,
            SortOrder::Technology => parts.technology,
            _ => relevance.score,
        };
        let kept = Kept {
            key,
            seq: self.seq,
            ranked: Ranked {
                item,
                relevance,
                stars_week,
            },
        };
        self.seq += 1;
        match self.limit {
            Some(limit) if self.by_relevance => {
                self.best.push(Reverse(kept));
                if self.best.len() > limit {
                    self.best.pop();
                }
            }
            Some(limit) if self.all.len() >= limit => {}
            _ => self.all.push(kept),
        }
    }

    /// How many items passed the filters so far, kept or not.
    pub const fn matched(&self) -> usize {
        self.seq
    }

    pub fn finish(self) -> Vec<Ranked> {
        let mut kept = if self.best.is_empty() {
            self.all
        } else {
            self.best.into_iter().map(|Reverse(kept)| kept).collect()
        };
        if self.by_relevance {
            kept.sort_unstable_by(|a, b| b.cmp(a));
        }
        kept.into_iter().map(|k| k.ranked).collect()
    }
}

/// A ranked item and its arrival order. Ordered from worst to best: lower
/// score first, then later arrival.
#[derive(Debug)]
struct Kept {
    /// What the sort orders by; ties fall back to relevance, then arrival.
    key: i32,
    seq: usize,
    ranked: Ranked,
}

impl Kept {
    fn key(&self) -> (i32, i32, Reverse<usize>) {
        (self.key, self.ranked.relevance.score, Reverse(self.seq))
    }
}

impl PartialEq for Kept {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Kept {}

impl PartialOrd for Kept {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Kept {
    /// Greater is better.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.key().cmp(&other.key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentri_core::{
        CanonicalUrl, Category, InteractionState, Interest, Opportunity, OpportunityId, Priority,
        SourceKind,
    };

    fn item(id: i64, title: &str) -> FeedItem {
        let url = CanonicalUrl::parse(&format!("https://x.example/{id}")).unwrap();
        let mut o = Opportunity::new(SourceKind::Rss, "f", url.as_str(), &url, title, Utc::now());
        o.category = Category::Other;
        FeedItem {
            id: OpportunityId(id),
            opportunity: o,
            state: InteractionState::default(),
        }
    }

    fn profile() -> Profile {
        Profile {
            interests: vec![Interest {
                name: "Rust".into(),
                keywords: vec!["rust".into()],
                categories: vec![],
                priority: Priority::High,
            }],
            ..Profile::default()
        }
    }

    #[test]
    fn keeping_the_best_while_reading_matches_a_stable_sort() {
        let titles = ["Rust meetup", "Cooking", "Rust", "Gardening", "rust rust"];
        let items: Vec<FeedItem> = (0..60)
            .map(|i| item(i, titles[usize::try_from(i).unwrap() % titles.len()]))
            .collect();
        let (p, d, w, a, now) = (
            profile(),
            Discovery::default(),
            Weights::default(),
            Affinity::default(),
            Utc::now(),
        );
        let scorer = Scorer {
            profile: &p,
            discovery: &d,
            weights: &w,
            affinity: &a,
            stack: None,
            now,
        };
        for (limit, sort, min_score) in [
            (Some(7), SortOrder::Relevance, None),
            (Some(0), SortOrder::Relevance, None),
            (Some(100), SortOrder::Relevance, None),
            (None, SortOrder::Relevance, Some(1)),
            (Some(5), SortOrder::Newest, None),
            (Some(5), SortOrder::Relevance, Some(1)),
        ] {
            let query = FeedQuery {
                limit,
                sort,
                min_score,
                ..FeedQuery::default()
            };
            let mut expected: Vec<(i64, i32)> = items
                .iter()
                .map(|i| (i.id.0, scorer.score(&i.opportunity).score))
                .filter(|(_, score)| min_score.is_none_or(|min| *score >= min))
                .collect();
            if sort == SortOrder::Relevance {
                expected.sort_by_key(|(_, score)| std::cmp::Reverse(*score));
            }
            expected.truncate(limit.map_or(usize::MAX, |l| l as usize));
            let got: Vec<(i64, i32)> = rank(items.clone(), &query, &p, &d, &w, &a, now)
                .iter()
                .map(|r| (r.item.id.0, r.relevance.score))
                .collect();
            assert_eq!(got, expected, "{limit:?} {sort:?} {min_score:?}");
        }
    }

    #[test]
    fn sorts_by_score_and_keeps_low_scores() {
        let items = vec![
            item(1, "Cooking"),
            item(2, "Rust meetup"),
            item(3, "Gardening"),
        ];
        let ranked = rank(
            items,
            &FeedQuery::default(),
            &profile(),
            &Discovery::default(),
            &Weights::default(),
            &Affinity::default(),
            Utc::now(),
        );
        let ids: Vec<i64> = ranked.iter().map(|r| r.item.id.0).collect();
        assert_eq!(ids, [2, 1, 3]);
    }

    #[test]
    fn honors_min_score_limit_and_explicit_sort() {
        let items = vec![item(1, "Cooking"), item(2, "Rust meetup")];
        let query = FeedQuery {
            min_score: Some(1),
            ..FeedQuery::default()
        };
        let ranked = rank(
            items.clone(),
            &query,
            &profile(),
            &Discovery::default(),
            &Weights::default(),
            &Affinity::default(),
            Utc::now(),
        );
        assert_eq!(ranked.len(), 1);

        let newest = FeedQuery {
            sort: SortOrder::Newest,
            limit: Some(1),
            ..FeedQuery::default()
        };
        let ranked = rank(
            items,
            &newest,
            &profile(),
            &Discovery::default(),
            &Weights::default(),
            &Affinity::default(),
            Utc::now(),
        );
        assert_eq!(ranked[0].item.id.0, 1);
    }

    #[test]
    fn interests_and_location_orders_use_their_share_of_the_score() {
        let mut rust_far = item(1, "Rust conference");
        rust_far.opportunity.location = Some("Berlin, Germany".into());
        rust_far.opportunity.modality = sentri_core::Modality::InPerson;
        let mut near = item(2, "Cooking club");
        near.opportunity.location = Some("Cusco, Peru".into());
        near.opportunity.modality = sentri_core::Modality::InPerson;
        let p = Profile {
            home_city: Some("Cusco".into()),
            country_code: Some("PE".into()),
            ..profile()
        };
        let order = |sort: SortOrder| -> Vec<i64> {
            let query = FeedQuery {
                sort,
                ..FeedQuery::default()
            };
            rank(
                vec![rust_far.clone(), near.clone()],
                &query,
                &p,
                &Discovery::default(),
                &Weights::default(),
                &Affinity::default(),
                Utc::now(),
            )
            .iter()
            .map(|r| r.item.id.0)
            .collect()
        };
        assert_eq!(order(SortOrder::Interests), [1, 2]);
        assert_eq!(order(SortOrder::Location), [2, 1]);
    }

    #[test]
    fn technology_order_uses_the_stack_share_and_ties_fall_back_to_relevance() {
        use sentri_core::github::{ProfileTech, TechProfile, Tier};
        let stack = TechProfile {
            techs: vec![ProfileTech {
                id: "go".into(),
                name: "Go".into(),
                kind: None,
                tier: Tier::Predominant,
                active: false,
                repos: 3,
                projects: vec!["api".into()],
                terms: vec!["go".into()],
            }],
            ..TechProfile::default()
        };
        // Rust is an interest (higher relevance), Go only your stack.
        let items = vec![
            item(1, "Rust meetup"),
            item(2, "Go workshop"),
            item(3, "Knitting circle"),
            item(4, "Rust and Go summit"),
        ];
        let p = profile();
        let order = |sort: SortOrder| -> Vec<i64> {
            let query = FeedQuery {
                sort,
                ..FeedQuery::default()
            };
            let scorer = Scorer {
                profile: &p,
                discovery: &Discovery::default(),
                weights: &Weights::default(),
                affinity: &Affinity::default(),
                stack: Some(&stack),
                now: Utc::now(),
            };
            let mut ranker = Ranker::new(&query, &scorer);
            for i in items.clone() {
                ranker.push(i);
            }
            ranker.finish().iter().map(|r| r.item.id.0).collect()
        };
        assert_eq!(
            order(SortOrder::Technology),
            [4, 2, 1, 3],
            "Go first; the tie between 4 and 2 goes to the more relevant one; \
             then relevance, then arrival"
        );
    }
}
