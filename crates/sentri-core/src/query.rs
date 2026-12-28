//! Feed views and filters, independent of how they are executed.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use crate::{Category, Flag, Language, Modality, Region, SourceKind};

/// A named slice of the feed. Category views include every non-dismissed item
/// of those categories; flag views include items with that flag set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedView {
    #[default]
    Discover,
    /// Opportunities that match your projects or interests, best first
    /// (the filter needs the score: see `Relevance::personal`).
    Recommended,
    News,
    /// Opportunities and news together (global search).
    All,
    Jobs,
    Courses,
    Events,
    Hackathons,
    Scholarships,
    Volunteering,
    OpenSource,
    Communities,
    CallForSpeakers,
    Travel,
    Liked,
    Saved,
    Interesting,
    Applied,
    Enrolled,
    Completed,
    Dismissed,
    History,
}

impl FeedView {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Discover => "Discover",
            Self::Recommended => "Recommended",
            Self::News => "Tech News",
            Self::All => "Everything",
            Self::Jobs => "Jobs",
            Self::Courses => "Courses",
            Self::Events => "Events",
            Self::Hackathons => "Hackathons",
            Self::Scholarships => "Scholarships",
            Self::Volunteering => "Volunteering",
            Self::OpenSource => "Open Source",
            Self::Communities => "Communities",
            Self::CallForSpeakers => "Call for Speakers",
            Self::Travel => "Travel",
            Self::Liked => "Likes",
            Self::Saved => "Saved",
            Self::Interesting => "Interesting",
            Self::Applied => "Applications",
            Self::Enrolled => "Enrollments",
            Self::Completed => "Completed",
            Self::Dismissed => "Dismissed",
            Self::History => "History",
        }
    }

    /// Categories shown by this view, or `None` for "any category".
    pub const fn categories(self) -> Option<&'static [Category]> {
        Some(match self {
            Self::Jobs => &[Category::Job, Category::Internship],
            Self::Courses => &[Category::Course, Category::Training],
            Self::Events => &[
                Category::Event,
                Category::Conference,
                Category::Workshop,
                Category::Meetup,
            ],
            Self::Hackathons => &[Category::Hackathon, Category::Competition],
            Self::Scholarships => &[
                Category::Scholarship,
                Category::Fellowship,
                Category::Exchange,
            ],
            Self::Volunteering => &[Category::Volunteering],
            Self::OpenSource => &[Category::OpenSource],
            Self::Communities => &[Category::Community],
            Self::CallForSpeakers => &[Category::CallForSpeakers],
            _ => return None,
        })
    }

    /// Flag that must be set for an item to appear, if any.
    pub const fn required_flag(self) -> Option<Flag> {
        match self {
            Self::Liked => Some(Flag::Liked),
            Self::Saved => Some(Flag::Saved),
            Self::Interesting => Some(Flag::Interesting),
            Self::Applied => Some(Flag::Applied),
            Self::Enrolled => Some(Flag::Enrolled),
            Self::Completed => Some(Flag::Completed),
            Self::Dismissed => Some(Flag::Dismissed),
            _ => None,
        }
    }

    /// Content shown: `Some(News)` for Tech News, `Some(Opportunity)` for
    /// discovery views, `None` (both) for personal lists.
    pub const fn content(self) -> Option<crate::ContentKind> {
        match self {
            Self::News => Some(crate::ContentKind::News),
            Self::Discover
            | Self::Recommended
            | Self::Jobs
            | Self::Courses
            | Self::Events
            | Self::Hackathons
            | Self::Scholarships
            | Self::Volunteering
            | Self::OpenSource
            | Self::Communities
            | Self::CallForSpeakers
            | Self::Travel => Some(crate::ContentKind::Opportunity),
            _ => None,
        }
    }

    /// Whether the language of the profile applies: discovery views and news.
    /// Personal lists show everything you put in them, and projects are
    /// described in English whatever language you read.
    pub const fn follows_language(self) -> bool {
        (self.content().is_some() && !matches!(self, Self::OpenSource)) || matches!(self, Self::All)
    }

    /// Whether only items matching your projects or interests are shown.
    pub const fn personal_only(self) -> bool {
        matches!(self, Self::Recommended)
    }

    /// Whether dismissed items are hidden. Explicit flag views show everything
    /// the user marked, even if it was later dismissed.
    pub const fn hides_dismissed(self) -> bool {
        self.required_flag().is_none() && !matches!(self, Self::History)
    }
}

/// Price filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceFilter {
    Free,
    Paid,
}

/// Kinds of item offered by the filter panel. Each groups the categories a
/// person means by it; `News` is the news feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Jobs,
    Internships,
    Scholarships,
    Hackathons,
    Events,
    Courses,
    Competitions,
    OpenSource,
    News,
    Communities,
}

impl Kind {
    pub const ALL: [Self; 10] = [
        Self::Jobs,
        Self::Internships,
        Self::Scholarships,
        Self::Hackathons,
        Self::Events,
        Self::Courses,
        Self::Competitions,
        Self::OpenSource,
        Self::News,
        Self::Communities,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Jobs => "Jobs",
            Self::Internships => "Internships",
            Self::Scholarships => "Scholarships",
            Self::Hackathons => "Hackathons",
            Self::Events => "Events",
            Self::Courses => "Courses",
            Self::Competitions => "Competitions",
            Self::OpenSource => "Open Source",
            Self::News => "News",
            Self::Communities => "Communities",
        }
    }

    /// Categories of the kind; empty for news (a content kind).
    pub const fn categories(self) -> &'static [Category] {
        match self {
            Self::Jobs => &[Category::Job],
            Self::Internships => &[Category::Internship],
            Self::Scholarships => &[
                Category::Scholarship,
                Category::Fellowship,
                Category::Exchange,
            ],
            Self::Hackathons => &[Category::Hackathon],
            Self::Events => &[
                Category::Event,
                Category::Conference,
                Category::Workshop,
                Category::Meetup,
                Category::CallForSpeakers,
            ],
            Self::Courses => &[Category::Course, Category::Training],
            Self::Competitions => &[Category::Competition],
            Self::OpenSource => &[Category::OpenSource],
            Self::News => &[],
            Self::Communities => &[Category::Community],
        }
    }
}

/// What the user did with an item. A status filter keeps items in any of
/// the selected states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    /// Never opened.
    New,
    Saved,
    /// Liked.
    Favorite,
    Dismissed,
    Applied,
    /// Has an entry in SENTRI's calendar.
    Scheduled,
    /// Opened at least once (the opposite of `New`).
    Read,
}

impl ItemStatus {
    pub const ALL: [Self; 7] = [
        Self::New,
        Self::Read,
        Self::Saved,
        Self::Favorite,
        Self::Dismissed,
        Self::Applied,
        Self::Scheduled,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Saved => "Saved",
            Self::Favorite => "Favorite",
            Self::Dismissed => "Dismissed",
            Self::Applied => "Applied",
            Self::Scheduled => "Scheduled",
            Self::Read => "Read",
        }
    }
}

/// When an item happens: its event dates, its deadline or, for news, its
/// publication. Ranges are in the user's local days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateFilter {
    Today,
    /// Today and the next six days.
    Next7Days,
    /// Today and the next 29 days.
    Next30Days,
    /// Any date from now on (undated items excluded).
    Upcoming,
    /// From one local day to another, both included.
    Custom {
        from: NaiveDate,
        to: NaiveDate,
    },
}

/// Instants and day boundaries a [`DateFilter`] stands for.
///
/// Dates published without a time are stored at midnight UTC and compared by
/// day (`days`); timed values by instant (`instants`). Ends are exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateRange {
    pub instants: (DateTime<Utc>, Option<DateTime<Utc>>),
    pub days: (DateTime<Utc>, Option<DateTime<Utc>>),
}

impl DateFilter {
    /// Presets offered by the filter panel (custom ranges are typed).
    pub const PRESETS: [Self; 4] = [
        Self::Today,
        Self::Next7Days,
        Self::Next30Days,
        Self::Upcoming,
    ];

    pub fn label(self) -> String {
        match self {
            Self::Today => "Today".into(),
            Self::Next7Days => "Next 7 days".into(),
            Self::Next30Days => "Next 30 days".into(),
            Self::Upcoming => "Upcoming".into(),
            Self::Custom { from, to } => format!("{from} → {to}"),
        }
    }

    /// The range at `now`, for a user `utc_offset` seconds east of UTC.
    pub fn range(self, now: DateTime<Utc>, utc_offset: i32) -> DateRange {
        let offset = chrono::FixedOffset::east_opt(utc_offset)
            .unwrap_or_else(|| chrono::FixedOffset::east_opt(0).expect("zero offset"));
        let today = now.with_timezone(&offset).date_naive();
        let (from, to) = match self {
            Self::Today => (today, Some(today)),
            Self::Next7Days => (today, today.checked_add_days(chrono::Days::new(6))),
            Self::Next30Days => (today, today.checked_add_days(chrono::Days::new(29))),
            Self::Upcoming => (today, None),
            Self::Custom { from, to } => (from.min(to), Some(from.max(to))),
        };
        let after = |day: NaiveDate| day.checked_add_days(chrono::Days::new(1));
        let local_midnight = |day: NaiveDate| {
            day.and_hms_opt(0, 0, 0)
                .and_then(|t| t.and_local_timezone(offset).single())
                .map(|t| t.to_utc())
        };
        let utc_midnight = |day: NaiveDate| day.and_hms_opt(0, 0, 0).map(|t| t.and_utc());
        let start = if self == Self::Upcoming {
            now
        } else {
            local_midnight(from).unwrap_or(now)
        };
        DateRange {
            instants: (start, to.and_then(after).and_then(local_midnight)),
            days: (
                utc_midnight(from).unwrap_or(now),
                to.and_then(after).and_then(utc_midnight),
            ),
        }
    }
}

/// Sort order of the feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    /// Highest relevance first.
    #[default]
    Relevance,
    /// Most recently discovered first.
    Newest,
    /// Closest upcoming deadline first.
    Deadline,
    /// Closest upcoming date (event start or deadline) first; past and
    /// undated items last.
    Soonest,
    /// Best match with the interests (configured, GitHub, learned) first.
    Interests,
    /// Closest to home first (city, country, region, open to you).
    Location,
    /// Best match with the technologies of your GitHub projects first.
    Technology,
    /// Grouped by category (A–Z), newest first in each.
    Category,
    /// Grouped by source name (A–Z), newest first in each.
    Source,
    /// Projects that gained most stars on GitHub this week first; the rest
    /// follows by relevance.
    Trending,
}

impl SortOrder {
    /// Order the sort cycles through.
    pub const ALL: [Self; 10] = [
        Self::Relevance,
        Self::Newest,
        Self::Soonest,
        Self::Deadline,
        Self::Interests,
        Self::Technology,
        Self::Location,
        Self::Category,
        Self::Source,
        Self::Trending,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::Newest => "newest",
            Self::Deadline => "deadline",
            Self::Soonest => "soonest",
            Self::Interests => "interests",
            Self::Location => "location",
            Self::Technology => "technology",
            Self::Category => "category",
            Self::Source => "source",
            Self::Trending => "stars this week",
        }
    }

    /// Whether the order comes from the scorer (computed in Rust over every
    /// candidate) rather than from a stored column.
    pub const fn by_score(self) -> bool {
        matches!(
            self,
            Self::Relevance | Self::Interests | Self::Location | Self::Technology | Self::Trending
        )
    }

    /// The order a view starts with instead of relevance.
    pub const fn natural(view: FeedView) -> Option<Self> {
        match view {
            FeedView::CallForSpeakers => Some(Self::Deadline),
            FeedView::OpenSource => Some(Self::Trending),
            _ => None,
        }
    }

    #[must_use]
    pub const fn next(self) -> Self {
        let mut i = 0;
        while i < Self::ALL.len() {
            if Self::ALL[i] as u8 == self as u8 {
                return Self::ALL[(i + 1) % Self::ALL.len()];
            }
            i += 1;
        }
        Self::Relevance
    }
}

/// Every filter the feed supports. `None`/empty means "no restriction".
/// Missing fields deserialize to their defaults, so saved filters survive
/// new fields.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
// Boolean filters are independent toggles exposed directly in the UI.
#[allow(clippy::struct_excessive_bools)]
pub struct FeedQuery {
    pub view: FeedView,
    /// Search text; every term must match (syntax in [`crate::search`]).
    pub text: Option<String>,
    pub sources: Vec<SourceKind>,
    pub categories: Vec<Category>,
    /// Items of any of these kinds (see [`Kind`]).
    pub kinds: Vec<Kind>,
    pub modalities: Vec<Modality>,
    /// Technologies: items naming any of them as a whole word in the title,
    /// description or tags.
    pub technologies: Vec<String>,
    /// Items open to candidates from anywhere ("Worldwide", "Anywhere").
    pub worldwide: bool,
    pub location: Option<String>,
    /// Cities: items in one of them, or in one of `countries`/`regions`
    /// (the place filters of the panel add up).
    pub cities: Vec<String>,
    /// ISO alpha-2 codes: items in, or open to, one of these countries.
    pub countries: Vec<String>,
    /// Items in, or open to, one of these regions.
    pub regions: Vec<Region>,
    /// Only this language (items of unknown language stay). `None` follows
    /// `profile.language`, filled in by the application.
    pub language: Option<Language>,
    pub price: Option<PriceFilter>,
    pub with_certificate: bool,
    pub with_prizes: bool,
    pub with_travel: bool,
    pub open_to_country: bool,
    /// The user's country (ISO alpha-2), filled in by the application so
    /// `open_to_country` also honors published candidate locations.
    pub home_country: Option<String>,
    pub deadline_before: Option<DateTime<Utc>>,
    /// Hide items whose deadline already passed.
    pub only_upcoming: bool,
    /// Hide items whose date has not passed yet.
    pub only_past: bool,
    /// Items in any of these states (see [`ItemStatus`]).
    pub statuses: Vec<ItemStatus>,
    pub date: Option<DateFilter>,
    /// The user's offset from UTC in seconds, filled in by the application,
    /// so `date` follows local days.
    pub utc_offset: i32,
    /// Connector names (as in `config.toml`): items seen in any of them.
    pub source_names: Vec<String>,
    pub min_score: Option<i32>,
    pub sort: SortOrder,
    pub limit: Option<u32>,
}

impl FeedQuery {
    pub fn view(view: FeedView) -> Self {
        Self {
            view,
            ..Self::default()
        }
    }

    /// Whether the query filters by place in a way storage cannot express
    /// in SQL (countries, regions, eligibility read from `work_from`).
    pub fn filters_geography(&self) -> bool {
        !self.countries.is_empty()
            || !self.regions.is_empty()
            || !self.cities.is_empty()
            || self.open_to_country
            || self.worldwide
    }

    /// The language items must be written in, when there is a restriction.
    pub fn required_language(&self) -> Option<Language> {
        self.language.filter(|l| *l != Language::Any)
    }

    /// Whether some filter cannot be expressed in SQL, so storage has to
    /// check each candidate with [`FeedQuery::matches_text_and_place`].
    pub fn filters_in_rust(&self) -> bool {
        self.filters_geography() || self.required_language().is_some()
    }

    /// The filters storage cannot express in SQL, applied to one item.
    pub fn matches_text_and_place(&self, o: &crate::Opportunity) -> bool {
        self.required_language().is_none_or(|l| l.accepts_item(o))
            && (!self.filters_geography() || self.geo_matches(o))
    }

    /// FTS5 expression for the search text and the technology filter
    /// together (both must match).
    pub fn fts5(&self) -> Option<String> {
        let parts: Vec<String> = [
            self.search().fts5(),
            crate::Search::any_of(crate::SearchField::Tech, &self.technologies),
        ]
        .into_iter()
        .flatten()
        .collect();
        (!parts.is_empty()).then(|| parts.join(" AND "))
    }

    /// Whether dismissed items are left out: views hide them unless the
    /// status filter asks for them.
    pub fn hides_dismissed(&self) -> bool {
        self.view.hides_dismissed() && !self.statuses.contains(&ItemStatus::Dismissed)
    }

    /// Geographic part of the filter, applied to one item.
    pub fn geo_matches(&self, o: &crate::Opportunity) -> bool {
        if self.worldwide
            && !crate::geo::work_reach(o).worldwide
            && !crate::geo::located(o).worldwide
        {
            return false;
        }
        if self.open_to_country
            && crate::geo::effective_eligibility(o, self.home_country.as_deref())
                != crate::Eligibility::Open
        {
            return false;
        }
        if self.cities.is_empty() {
            return crate::geo::matches(o, &self.countries, &self.regions);
        }
        let place = [o.location.as_deref(), o.country.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let in_city = self
            .cities
            .iter()
            .any(|c| crate::profile::contains_term(&place, &c.trim().to_lowercase()));
        in_city
            || ((!self.countries.is_empty() || !self.regions.is_empty())
                && crate::geo::matches(o, &self.countries, &self.regions))
    }

    /// The search text, parsed (see [`crate::search`]).
    pub fn search(&self) -> crate::Search {
        crate::Search::parse(self.text.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_map_to_filters() {
        assert_eq!(FeedView::Saved.required_flag(), Some(Flag::Saved));
        assert!(!FeedView::Saved.hides_dismissed());
        assert!(FeedView::Discover.hides_dismissed());
        assert!(
            FeedView::Jobs
                .categories()
                .unwrap()
                .contains(&Category::Internship)
        );
        assert_eq!(
            FeedView::Communities.categories(),
            Some(&[Category::Community][..])
        );
        assert_eq!(
            FeedView::CallForSpeakers.categories(),
            Some(&[Category::CallForSpeakers][..])
        );
        assert_eq!(FeedView::Discover.categories(), None);
    }

    #[test]
    fn geography_filters_use_published_locations() {
        let url = crate::CanonicalUrl::parse("https://jobs.example/1").unwrap();
        let mut o = crate::Opportunity::new(
            SourceKind::Manual,
            "m",
            url.as_str(),
            &url,
            "Remote engineer",
            chrono::Utc::now(),
        );
        o.work_from = vec!["LATAM".into()];
        let open = FeedQuery {
            open_to_country: true,
            home_country: Some("PE".into()),
            ..FeedQuery::default()
        };
        assert!(open.filters_geography());
        assert!(open.geo_matches(&o));
        let elsewhere = FeedQuery {
            home_country: Some("DE".into()),
            ..open.clone()
        };
        assert!(!elsewhere.geo_matches(&o));
        let europe = FeedQuery {
            regions: vec![Region::Europe],
            ..FeedQuery::default()
        };
        assert!(!europe.geo_matches(&o));
        assert!(!FeedQuery::default().filters_geography());
        assert!(FeedQuery::default().geo_matches(&o), "the whole world");
    }

    #[test]
    fn cities_add_up_with_countries_and_regions() {
        let url = crate::CanonicalUrl::parse("https://events.example/1").unwrap();
        let mut o = crate::Opportunity::new(
            SourceKind::Manual,
            "m",
            url.as_str(),
            &url,
            "Meetup",
            chrono::Utc::now(),
        );
        o.location = Some("Cusco, Perú".into());
        let cusco = FeedQuery {
            cities: vec!["cusco".into()],
            ..FeedQuery::default()
        };
        assert!(cusco.filters_geography());
        assert!(cusco.geo_matches(&o));
        let lima = FeedQuery {
            cities: vec!["Lima".into()],
            ..FeedQuery::default()
        };
        assert!(!lima.geo_matches(&o));
        let lima_or_latam = FeedQuery {
            regions: vec![Region::LatinAmerica],
            ..lima
        };
        assert!(lima_or_latam.geo_matches(&o));
    }

    #[test]
    fn dismissed_status_shows_dismissed_items() {
        let mut q = FeedQuery::view(FeedView::Jobs);
        assert!(q.hides_dismissed());
        q.statuses = vec![ItemStatus::Dismissed];
        assert!(!q.hides_dismissed());
    }

    #[test]
    fn date_ranges_follow_local_days() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().to_utc();
        // 23:00 in Lima (UTC-5) is already the next day in UTC.
        let now = at("2026-12-12T04:00:00Z");
        let lima = -5 * 3600;
        let today = DateFilter::Today.range(now, lima);
        assert_eq!(today.instants.0, at("2026-12-11T05:00:00Z"));
        assert_eq!(today.instants.1, Some(at("2026-12-12T05:00:00Z")));
        assert_eq!(today.days.0, at("2026-12-11T00:00:00Z"));
        assert_eq!(today.days.1, Some(at("2026-12-12T00:00:00Z")));
        let week = DateFilter::Next7Days.range(now, lima);
        assert_eq!(week.instants.1, Some(at("2026-12-18T05:00:00Z")));
        let upcoming = DateFilter::Upcoming.range(now, lima);
        assert_eq!(upcoming.instants, (now, None));
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let custom = DateFilter::Custom {
            from: d("2026-12-20"),
            to: d("2026-12-01"),
        }
        .range(now, 0);
        assert_eq!(custom.days.0, at("2026-12-01T00:00:00Z"), "reversed ends");
        assert_eq!(custom.days.1, Some(at("2026-12-21T00:00:00Z")));
    }

    #[test]
    fn sort_cycle_visits_every_order_once() {
        let mut seen = vec![SortOrder::Relevance];
        let mut sort = SortOrder::Relevance.next();
        while sort != SortOrder::Relevance {
            assert!(!seen.contains(&sort));
            seen.push(sort);
            sort = sort.next();
        }
        assert_eq!(seen, SortOrder::ALL);
        assert!(SortOrder::Interests.by_score() && !SortOrder::Soonest.by_score());
    }

    #[test]
    fn parses_the_search_text() {
        let q = FeedQuery {
            text: Some("  Rust  org:Acme ".into()),
            ..FeedQuery::default()
        };
        assert_eq!(q.search().terms.len(), 2);
        assert!(FeedQuery::default().search().is_empty());
    }
}
