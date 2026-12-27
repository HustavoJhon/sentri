//! Transparent, rule-based relevance scoring (see ADR-0003).
//!
//! The score is the sum of rule contributions. Every contribution carries a
//! human readable reason so the UI can explain recommendations. Scores only
//! affect ordering: nothing is ever hidden for being irrelevant.

use std::cell::RefCell;

use aho_corasick::AhoCorasick;
use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::geo::{self, Reach, Region};
use crate::github::matching::{TechProfile, Tier};
use crate::profile::contains_term;
use crate::{
    Category, Discovery, Eligibility, InteractionState, Level, Modality, Opportunity, Profile,
};

/// Points awarded by each rule. Configurable from `config.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Weights {
    /// Per matching interest keyword, multiplied by the interest priority.
    pub interest_keyword: i32,
    /// When the category belongs to an interest, multiplied by priority.
    pub interest_category: i32,
    pub home_city: i32,
    pub home_country: i32,
    pub preferred_modality: i32,
    pub eligible: i32,
    pub not_eligible: i32,
    pub free: i32,
    pub certificate: i32,
    pub prizes: i32,
    pub travel: i32,
    pub deadline_soon: i32,
    pub deadline_passed: i32,
    /// Events that already took place, wherever they were.
    pub event_passed: i32,
    pub avoid_keyword: i32,
    /// Points per unit of learned affinity.
    pub affinity_unit: i32,
    /// Maximum absolute contribution of learned affinity.
    pub affinity_cap: i32,
    /// Days before a deadline considered "soon".
    pub deadline_soon_days: i64,
    /// News published in the last 24 hours.
    pub news_fresh: i32,
    /// News older than a week.
    pub news_stale: i32,
    /// When the item belongs to a topic chosen during onboarding.
    pub topic: i32,
    /// Opportunities abroad that are open to you (`discovery.international`).
    pub international: i32,
    /// Opportunities elsewhere in your region, e.g. Latin America
    /// (`discovery.regional`).
    pub home_region: i32,
    /// Remote opportunities whose published locations include you
    /// (`discovery.remote`).
    pub remote_open: i32,
    /// In, or open to, one of `discovery.countries`.
    pub preferred_country: i32,
    /// In, or open to, one of `discovery.regions`.
    pub preferred_region: i32,
    /// Per technology of your projects named by the item, by tier (see
    /// `sentri_core::github::matching`); the best three add up.
    pub stack_predominant: i32,
    pub stack_recurrent: i32,
    pub stack_detected: i32,
    pub stack_mentioned: i32,
    pub stack_topic: i32,
    /// Extra when one of its repositories had a recent push.
    pub stack_active: i32,
    /// Maximum contribution of your stack.
    pub stack_cap: i32,
    /// Your stack counts this many times in jobs, where it matters most.
    pub stack_jobs: i32,
    /// Jobs that ask for your level (`profile.level`).
    pub level_match: i32,
    /// Jobs two or more levels away from yours.
    pub level_far: i32,
    /// In person outside your region of the world, without travel covered.
    pub in_person_far: i32,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            interest_keyword: 6,
            interest_category: 4,
            home_city: 45,
            home_country: 8,
            preferred_modality: 5,
            eligible: 8,
            not_eligible: -30,
            free: 4,
            certificate: 4,
            prizes: 5,
            travel: 12,
            deadline_soon: 10,
            deadline_passed: -40,
            event_passed: -100,
            avoid_keyword: -20,
            affinity_unit: 3,
            affinity_cap: 24,
            deadline_soon_days: 14,
            news_fresh: 12,
            news_stale: -15,
            topic: 8,
            international: 4,
            home_region: 6,
            remote_open: 5,
            preferred_country: 6,
            preferred_region: 4,
            stack_predominant: 12,
            stack_recurrent: 8,
            stack_detected: 4,
            stack_mentioned: 2,
            stack_topic: 3,
            stack_active: 2,
            stack_cap: 24,
            stack_jobs: 2,
            level_match: 30,
            level_far: -80,
            in_person_far: -20,
        }
    }
}

/// What affinity learns from an item the user interacted with.
#[derive(Debug, Clone, Copy)]
pub struct Interacted<'a> {
    pub category: Category,
    pub tags: &'a [String],
    pub offers_travel: bool,
    pub state: &'a InteractionState,
}

/// Preferences learned from past interactions.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Affinity {
    categories: HashMap<Category, i32>,
    tags: HashMap<String, i32>,
    travel: i32,
}

impl Affinity {
    /// Signal strength of an interaction state (positive = wants more like it).
    fn signal(state: &InteractionState) -> i32 {
        let mut s = 0;
        if state.liked {
            s += 2;
        }
        if state.saved {
            s += 3;
        }
        if state.interesting {
            s += 1;
        }
        if state.applied || state.enrolled {
            s += 3;
        }
        if state.dismissed {
            s -= 3;
        }
        s
    }

    /// Builds affinity from opportunities the user interacted with.
    pub fn learn<'a>(
        items: impl IntoIterator<Item = (&'a Opportunity, &'a InteractionState)>,
    ) -> Self {
        Self::learn_from(items.into_iter().map(|(o, state)| Interacted {
            category: o.category,
            tags: &o.tags,
            offers_travel: o.perks.offers_travel(),
            state,
        }))
    }

    /// Builds affinity from just what it reads of each interacted item.
    pub fn learn_from<'a>(items: impl IntoIterator<Item = Interacted<'a>>) -> Self {
        let mut affinity = Self::default();
        for item in items {
            let signal = Self::signal(item.state);
            if signal == 0 {
                continue;
            }
            *affinity.categories.entry(item.category).or_default() += signal;
            for tag in item.tags {
                *affinity.tags.entry(tag.clone()).or_default() += signal;
            }
            if item.offers_travel {
                affinity.travel += signal;
            }
        }
        affinity
    }

    pub fn is_empty(&self) -> bool {
        self.categories.is_empty() && self.tags.is_empty() && self.travel == 0
    }
}

/// One rule contribution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reason {
    pub points: i32,
    pub text: String,
}

/// Final score with its explanation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Relevance {
    pub score: i32,
    pub reasons: Vec<Reason>,
    /// What matched, in short (technologies, interests, place, modality),
    /// for the "Match:" line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub matched: Vec<String>,
    /// Your projects or interests matched (not only place or conditions).
    #[serde(default)]
    pub personal: bool,
}

impl Relevance {
    /// Maximum names in the "Match:" line.
    const SHOWN: usize = 5;

    /// `Match: Rust + PostgreSQL + Open Source + Remote`, when the item
    /// matches your projects or interests.
    pub fn summary(&self) -> Option<String> {
        (self.personal && !self.matched.is_empty()).then(|| {
            let shown: Vec<&str> = self
                .matched
                .iter()
                .take(Self::SHOWN)
                .map(String::as_str)
                .collect();
            format!("Match: {}", shown.join(" + "))
        })
    }

    fn tag(&mut self, name: impl Into<String>) {
        let name = name.into();
        if !self.matched.iter().any(|m| m.eq_ignore_ascii_case(&name)) {
            self.matched.push(name);
        }
    }

    fn add(&mut self, points: i32, text: impl Into<String>) {
        if points != 0 {
            self.score += points;
            self.reasons.push(Reason {
                points,
                text: text.into(),
            });
        }
    }
}

/// Everything the scorer needs besides the opportunity itself.
#[derive(Debug, Clone)]
pub struct Scorer<'a> {
    pub profile: &'a Profile,
    pub discovery: &'a Discovery,
    pub weights: &'a Weights,
    pub affinity: &'a Affinity,
    /// Your stack, from your GitHub projects; `None` without one.
    pub stack: Option<&'a TechProfile>,
    pub now: DateTime<Utc>,
}

impl<'a> Scorer<'a> {
    pub fn score(&self, o: &Opportunity) -> Relevance {
        self.prepare().score(o)
    }

    /// Works out once what does not depend on the item, for scoring many.
    pub fn prepare(&self) -> Prepared<'a> {
        let mut terms = TermsBuilder::default();
        let keywords = self
            .profile
            .interests
            .iter()
            .map(|i| i.keywords.iter().map(|k| terms.add(k)).collect())
            .collect();
        let avoid = self
            .profile
            .avoid_keywords
            .iter()
            .map(|k| terms.add(k))
            .collect();
        let stack = self
            .stack
            .map(|s| {
                s.techs
                    .iter()
                    .map(|t| t.terms.iter().filter_map(|term| terms.add(term)).collect())
                    .collect()
            })
            .unwrap_or_default();
        let home = self.profile.home_code();
        Prepared {
            scorer: self.clone(),
            terms: terms.build(),
            keywords,
            avoid,
            stack,
            city_names: self.profile.city_names(),
            location_terms: self.profile.location_terms(),
            home,
            home_region: home.and_then(Region::of),
            places: RefCell::default(),
            work: RefCell::default(),
        }
    }
}

/// A [`Scorer`] ready to score many items: lowercased keywords and location
/// terms are computed once, and place names read once per distinct text
/// (items from the same source tend to repeat them).
#[derive(Debug)]
pub struct Prepared<'a> {
    scorer: Scorer<'a>,
    /// Every interest and avoided keyword, searched in one pass.
    terms: Terms,
    /// Term of each interest keyword, by interest, in profile order.
    keywords: Vec<Vec<Option<usize>>>,
    /// Term of each avoided keyword.
    avoid: Vec<Option<usize>>,
    /// Terms of each technology of the stack, in profile order.
    stack: Vec<Vec<usize>>,
    city_names: Vec<String>,
    location_terms: Vec<String>,
    home: Option<&'static str>,
    home_region: Option<Region>,
    /// `geo::located`, by location and country text.
    places: RefCell<HashMap<PlaceKey, Reach>>,
    /// `geo::work_reach`, by the published list.
    work: RefCell<HashMap<Vec<String>, Reach>>,
}

/// Location and country text of an item.
type PlaceKey = (Option<String>, Option<String>);

/// Entries kept per place cache before it is cleared (bounds memory with
/// unusually varied data).
const PLACE_CACHE_LIMIT: usize = 4096;

/// How much of a score comes from interests, place and your GitHub stack,
/// for the "interests", "location" and "technology" sort orders. Same rules
/// as the total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Parts {
    /// Interests, discovery topics, avoided terms and learned affinity.
    pub interests: i32,
    /// Distance from home and eligibility from the user's country.
    pub location: i32,
    /// Technologies of your projects the item names (also in `interests`).
    pub technology: i32,
}

impl Prepared<'_> {
    pub fn score(&self, o: &Opportunity) -> Relevance {
        self.score_parts(o).0
    }

    /// The score and the share of it each sort order needs.
    pub fn score_parts(&self, o: &Opportunity) -> (Relevance, Parts) {
        let mut r = Relevance::default();
        let haystack = o.haystack();
        let found = self.terms.find(&haystack);
        self.stack(o, &found, &mut r);
        let technology = r.score;
        self.interests(o, &found, &mut r);
        self.topic(o, &mut r);
        let mut parts = Parts {
            interests: r.score,
            location: 0,
            technology,
        };
        let work = self.work_reach(o);
        let eligibility = if o.eligibility == Eligibility::Unknown {
            geo::eligibility(&work, self.home)
        } else {
            o.eligibility
        };
        let before = r.score;
        self.location(o, &work, eligibility, &mut r);
        parts.location = r.score - before;
        self.conditions(o, eligibility, &mut r);
        self.deadline(o, &mut r);
        self.freshness(o, &mut r);
        let before = r.score;
        self.avoid(&found, &mut r);
        self.level(o, &mut r);
        self.learned(o, &mut r);
        parts.interests += r.score - before;
        r.reasons.sort_by_key(|reason| -reason.points.abs());
        (r, parts)
    }

    fn located(&self, o: &Opportunity) -> Reach {
        if o.location.is_none() && o.country.is_none() {
            return Reach::default();
        }
        let key = (o.location.clone(), o.country.clone());
        let mut cache = self.places.borrow_mut();
        if let Some(reach) = cache.get(&key) {
            return reach.clone();
        }
        let reach = geo::located(o);
        if cache.len() >= PLACE_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(key, reach.clone());
        reach
    }

    fn work_reach(&self, o: &Opportunity) -> Reach {
        if o.work_from.is_empty() {
            return Reach::default();
        }
        let mut cache = self.work.borrow_mut();
        if let Some(reach) = cache.get(&o.work_from) {
            return reach.clone();
        }
        let reach = geo::work_reach(o);
        if cache.len() >= PLACE_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(o.work_from.clone(), reach.clone());
        reach
    }

    fn interests(&self, o: &Opportunity, found: &[bool], r: &mut Relevance) {
        let w = self.scorer.weights;
        for (interest, keywords) in self.scorer.profile.interests.iter().zip(&self.keywords) {
            let mult = interest.priority.multiplier();
            let hits: Vec<&str> = interest
                .keywords
                .iter()
                .zip(keywords)
                .filter(|(_, term)| term.is_some_and(|t| found[t]))
                .map(|(k, _)| k.as_str())
                .collect();
            if !hits.is_empty() {
                let n = i32::try_from(hits.len().min(3)).unwrap_or(3);
                r.add(
                    w.interest_keyword * mult * n,
                    format!("Matches interest '{}' ({})", interest.name, hits.join(", ")),
                );
                r.personal = true;
                if interest.name.chars().count() <= 24 {
                    r.tag(interest.name.clone());
                } else {
                    hits.iter().take(2).for_each(|h| r.tag(*h));
                }
            }
            if interest.categories.contains(&o.category) {
                r.add(
                    w.interest_category * mult,
                    format!("{} is relevant to '{}'", o.category, interest.name),
                );
                r.tag(o.category.to_string());
            }
        }
    }

    fn topic(&self, o: &Opportunity, r: &mut Relevance) {
        if let Some(topic) = self.scorer.discovery.topic_for(o) {
            r.add(
                self.scorer.weights.topic,
                format!("Matches your interest in {topic}"),
            );
            r.personal = true;
            r.tag(topic.to_string());
        }
    }

    /// Technologies of your projects the item names: the best three, by
    /// tier, up to `stack_cap` (times `stack_jobs` in jobs).
    fn stack(&self, o: &Opportunity, found: &[bool], r: &mut Relevance) {
        let Some(profile) = self.scorer.stack else {
            return;
        };
        let w = self.scorer.weights;
        let mut hits: Vec<(i32, &crate::github::matching::ProfileTech)> = profile
            .techs
            .iter()
            .zip(&self.stack)
            .filter(|(_, terms)| terms.iter().any(|t| found[*t]))
            .map(|(t, _)| {
                let base = match t.tier {
                    Tier::Predominant => w.stack_predominant,
                    Tier::Recurrent => w.stack_recurrent,
                    Tier::Detected => w.stack_detected,
                    Tier::Mentioned => w.stack_mentioned,
                    Tier::Topic => w.stack_topic,
                };
                (base + if t.active { w.stack_active } else { 0 }, t)
            })
            .collect();
        if hits.is_empty() {
            return;
        }
        // Stable: equal points keep the profile order (strongest tier first).
        hits.sort_by_key(|(points, _)| -points);
        hits.truncate(3);
        let points: i32 = hits.iter().map(|(p, _)| p).sum::<i32>().min(w.stack_cap)
            * if o.category.is_job() { w.stack_jobs } else { 1 };
        let named: Vec<String> = hits
            .iter()
            .map(|(_, t)| {
                let active = if t.active { ", active" } else { "" };
                format!(
                    "{} ({}{active}: {})",
                    t.name,
                    t.tier.label(),
                    t.projects.join(", ")
                )
            })
            .collect();
        r.add(
            points,
            format!("Matches your projects: {}", named.join("; ")),
        );
        r.personal = true;
        for (_, t) in &hits {
            r.tag(t.name.clone());
        }
    }

    /// Geographic scope, from closest to farthest: your city, your country,
    /// your region, remote work open to you, then anywhere else open to you.
    /// Only one of those applies. Scope only adds points: switching one off
    /// withholds its bonus but never hides an item.
    fn location(&self, o: &Opportunity, work: &Reach, eligibility: Eligibility, r: &mut Relevance) {
        let w = self.scorer.weights;
        let d = self.scorer.discovery;
        let place = [o.location.as_deref(), o.country.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let home = self.home;
        let here = self.located(o);
        // Announcements without a place often name the city in the title.
        let title = if place.is_empty() && o.category.is_dated_event() {
            o.title.to_lowercase()
        } else {
            String::new()
        };
        let in_city = self
            .city_names
            .iter()
            .any(|c| contains_term(&place, c) || contains_term(&title, c));
        let in_country = in_city
            || self.location_terms.iter().any(|t| contains_term(&place, t))
            || home.is_some_and(|h| here.countries.contains(&h));
        let home_region = self.home_region;
        let in_region = !in_country
            && home_region.is_some_and(|region| here.touches(region) && !here.worldwide);
        if in_city && d.local {
            r.add(w.home_city, "Takes place in your city");
            if let Some(city) = &self.scorer.profile.home_city {
                r.tag(city.trim().to_owned());
            }
        } else if in_country && d.national {
            r.add(w.home_country, "Takes place in your country");
            if let Some(country) = &self.scorer.profile.country {
                r.tag(country.trim().to_owned());
            }
        } else if in_region && d.regional {
            let region = home_region.map_or("your region", Region::label);
            r.add(w.home_region, format!("Takes place in {region}"));
        } else if !in_country
            && d.remote
            && o.modality == Modality::Online
            && eligibility == Eligibility::Open
        {
            r.add(w.remote_open, "Remote and open to where you live");
            r.tag("Remote");
        } else if !in_country
            && d.international
            && is_abroad(&place, o.modality)
            && eligibility != Eligibility::NotEligible
            && !self.location_terms.is_empty()
        {
            r.add(w.international, "International opportunity open to you");
        }
        if !in_country
            && !in_region
            && home.is_some()
            && !here.countries.is_empty()
            && o.modality == Modality::InPerson
            && !o.perks.offers_travel()
        {
            r.add(w.in_person_far, "In person, far from where you live");
        }
        self.preferred_places(&here, work, r);
        if o.modality != Modality::Unknown
            && self
                .scorer
                .profile
                .preferred_modalities
                .contains(&o.modality)
        {
            r.add(
                w.preferred_modality,
                format!("{} matches your preferred modality", o.modality),
            );
            r.tag(if o.modality == Modality::Online {
                "Remote".to_owned()
            } else {
                o.modality.to_string()
            });
        }
    }

    /// Countries and regions the user follows besides home.
    fn preferred_places(&self, here: &Reach, open: &Reach, r: &mut Relevance) {
        let d = self.scorer.discovery;
        let country = d.countries.iter().find_map(|c| {
            let code = crate::country::normalize_code(c)?;
            (here.countries.contains(&code) || (!open.worldwide && open.countries.contains(&code)))
                .then_some(code)
        });
        if let Some(code) = country {
            let name = crate::country::name(code).unwrap_or(code);
            r.add(
                self.scorer.weights.preferred_country,
                format!("In or open to {name}, a country you follow"),
            );
            return;
        }
        let region = d.regions.iter().find(|region| {
            (here.touches(**region) && !here.worldwide)
                || (!open.worldwide && open.touches(**region))
        });
        if let Some(region) = region {
            r.add(
                self.scorer.weights.preferred_region,
                format!("In or open to {region}, a region you follow"),
            );
        }
    }

    fn conditions(&self, o: &Opportunity, eligibility: Eligibility, r: &mut Relevance) {
        let w = self.scorer.weights;
        // Eligibility stated by the source earns the bonus. One read from the
        // published locations only penalizes a mismatch: a match is already
        // rewarded as "remote and open to where you live".
        match o.eligibility {
            Eligibility::Open => r.add(w.eligible, "Open to participants from your country"),
            Eligibility::NotEligible => r.add(w.not_eligible, "Not open to your country"),
            Eligibility::Unknown => {
                if eligibility == Eligibility::NotEligible {
                    r.add(
                        w.not_eligible,
                        format!("Only open to {}", o.work_from.join(", ")),
                    );
                }
            }
        }
        if o.cost.is_free() {
            r.add(w.free, "Free");
        }
        if o.perks.certificate == Some(true) {
            r.add(w.certificate, "Includes a certificate");
        }
        if o.perks.prizes.is_some() {
            r.add(w.prizes, "Offers prizes");
        }
        if o.perks.offers_travel() {
            r.add(w.travel, "Covers travel or accommodation");
        }
    }

    fn deadline(&self, o: &Opportunity, r: &mut Relevance) {
        let w = self.scorer.weights;
        let now = self.scorer.now;
        let Some(deadline) = o.dates.deadline else {
            // An event without an end time gets the rest of the day.
            let end = o
                .dates
                .ends_at
                .map(crate::dates::effective_end)
                .or_else(|| o.dates.starts_at.map(|s| s + Duration::days(1)));
            if o.category.is_dated_event() && end.is_some_and(|end| end < now) {
                r.add(w.event_passed, "Already took place");
            }
            return;
        };
        let deadline = crate::dates::effective_end(deadline);
        if deadline < now {
            r.add(w.deadline_passed, "Deadline has passed");
        } else if deadline - now <= Duration::days(w.deadline_soon_days) {
            r.add(w.deadline_soon, "Deadline is coming up soon");
        }
    }

    fn freshness(&self, o: &Opportunity, r: &mut Relevance) {
        if o.content != crate::ContentKind::News {
            return;
        }
        let published = o.dates.published_at.unwrap_or(o.discovered_at);
        let age = self.scorer.now - published;
        if age <= Duration::hours(24) {
            r.add(
                self.scorer.weights.news_fresh,
                "Published in the last 24 hours",
            );
        } else if age > Duration::days(7) {
            r.add(self.scorer.weights.news_stale, "Older than a week");
        }
    }

    fn avoid(&self, found: &[bool], r: &mut Relevance) {
        let hits: Vec<&str> = self
            .scorer
            .profile
            .avoid_keywords
            .iter()
            .zip(&self.avoid)
            .filter(|(_, term)| term.is_some_and(|t| found[t]))
            .map(|(k, _)| k.as_str())
            .collect();
        if !hits.is_empty() {
            r.add(
                self.scorer.weights.avoid_keyword,
                format!("Contains avoided terms ({})", hits.join(", ")),
            );
        }
    }

    /// How close the level a job asks for is to yours. One step away is
    /// within reach and changes nothing; neither does an unknown level.
    fn level(&self, o: &Opportunity, r: &mut Relevance) {
        let mine = self.scorer.profile.level;
        if mine == Level::Any || !o.category.is_job() {
            return;
        }
        let asked = Level::asked_by(o);
        let Some(closest) = asked.iter().min_by_key(|l| l.distance(mine)) else {
            return;
        };
        let w = self.scorer.weights;
        match closest.distance(mine) {
            0 => {
                r.add(
                    w.level_match,
                    format!("Asks for your level ({})", mine.as_str()),
                );
                r.tag(mine.as_str());
            }
            1 => {}
            _ => r.add(
                w.level_far,
                format!("Asks for {}; you are {}", closest.as_str(), mine.as_str()),
            ),
        }
    }

    fn learned(&self, o: &Opportunity, r: &mut Relevance) {
        let w = self.scorer.weights;
        let a = self.scorer.affinity;
        let mut units = a.categories.get(&o.category).copied().unwrap_or(0);
        let mut tag_units = 0;
        for tag in &o.tags {
            tag_units += a.tags.get(tag).copied().unwrap_or(0);
        }
        units += tag_units.clamp(-6, 6);
        if o.perks.offers_travel() {
            units += a.travel.clamp(-3, 3);
        }
        let points = (units * w.affinity_unit).clamp(-w.affinity_cap, w.affinity_cap);
        if points > 0 {
            r.add(points, "Similar to items you liked or saved");
        } else if points < 0 {
            r.add(points, "Similar to items you dismissed");
        }
    }
}

/// Collects distinct lowercased terms; empty ones never match.
#[derive(Debug, Default)]
struct TermsBuilder {
    patterns: Vec<String>,
}

impl TermsBuilder {
    fn add(&mut self, keyword: &str) -> Option<usize> {
        let lower = keyword.to_lowercase();
        if lower.is_empty() {
            return None;
        }
        Some(
            self.patterns
                .iter()
                .position(|p| *p == lower)
                .unwrap_or_else(|| {
                    self.patterns.push(lower);
                    self.patterns.len() - 1
                }),
        )
    }

    fn build(self) -> Terms {
        let count = self.patterns.len();
        match AhoCorasick::new(&self.patterns) {
            Ok(matcher) if count > 0 => Terms {
                matcher: Some(matcher),
                fallback: Vec::new(),
                count,
            },
            _ => Terms {
                matcher: None,
                fallback: self.patterns,
                count,
            },
        }
    }
}

/// Finds which terms appear as whole words in a text, all in one pass
/// (the same rule as [`contains_term`], for every term at once).
#[derive(Debug)]
struct Terms {
    /// Pattern `i` is term `i`.
    matcher: Option<AhoCorasick>,
    /// Used only if the automaton could not be built.
    fallback: Vec<String>,
    count: usize,
}

impl Terms {
    /// `found[term]` for every term.
    fn find(&self, haystack: &str) -> Vec<bool> {
        let mut found = vec![false; self.count];
        let Some(matcher) = &self.matcher else {
            for (slot, term) in found.iter_mut().zip(&self.fallback) {
                *slot = contains_term(haystack, term);
            }
            return found;
        };
        for m in matcher.find_overlapping_iter(haystack) {
            let slot = &mut found[m.pattern().as_usize()];
            if !*slot && crate::profile::whole_term_at(haystack, m.start(), m.end()) {
                *slot = true;
            }
        }
        found
    }
}

/// Whether a known place names somewhere concrete (not just "online").
fn is_abroad(place: &str, modality: Modality) -> bool {
    modality != Modality::Online
        && !place.trim().is_empty()
        && !["online", "remote", "virtual", "remoto"]
            .iter()
            .any(|t| contains_term(place, t))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Interest, Priority};
    use crate::{Action, CanonicalUrl, Flag, SourceKind};

    fn opp(title: &str, category: Category) -> Opportunity {
        let url = CanonicalUrl::parse(&format!("https://example.com/{}", title.len())).unwrap();
        let mut o = Opportunity::new(SourceKind::Manual, "m", url.as_str(), &url, title, now());
        o.category = category;
        o
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-13T12:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn profile() -> Profile {
        Profile {
            home_city: Some("Cusco".into()),
            country: Some("Peru".into()),
            location_aliases: vec!["Perú".into()],
            preferred_modalities: vec![Modality::Online],
            interests: vec![Interest {
                name: "AI".into(),
                keywords: vec!["ai".into(), "machine learning".into()],
                categories: vec![Category::Hackathon],
                priority: Priority::High,
            }],
            avoid_keywords: vec!["senior".into()],
            ..Profile::default()
        }
    }

    fn score(o: &Opportunity, affinity: &Affinity) -> Relevance {
        score_with(o, affinity, &Discovery::default())
    }

    fn score_with(o: &Opportunity, affinity: &Affinity, discovery: &Discovery) -> Relevance {
        let p = profile();
        let w = Weights::default();
        Scorer {
            profile: &p,
            discovery,
            weights: &w,
            affinity,
            stack: None,
            now: now(),
        }
        .score(o)
    }

    fn stack_profile() -> TechProfile {
        let tech = |id: &str, name: &str, tier, active, terms: &[&str]| {
            crate::github::matching::ProfileTech {
                id: id.into(),
                name: name.into(),
                kind: None,
                tier,
                active,
                repos: 2,
                projects: vec!["sentri".into(), "api".into()],
                terms: terms.iter().map(|t| (*t).to_owned()).collect(),
            }
        };
        TechProfile {
            techs: vec![
                tech("rust", "Rust", Tier::Predominant, true, &["rust"]),
                tech(
                    "postgresql",
                    "PostgreSQL",
                    Tier::Recurrent,
                    false,
                    &["postgresql", "postgres"],
                ),
                tech(
                    "typescript",
                    "TypeScript",
                    Tier::Detected,
                    false,
                    &["typescript"],
                ),
                tech("docker", "Docker", Tier::Detected, false, &["docker"]),
            ],
            repos: 3,
            built_at: None,
        }
    }

    fn score_stack(o: &Opportunity, stack: Option<&TechProfile>) -> Relevance {
        let p = Profile {
            interests: Vec::new(),
            ..profile()
        };
        let w = Weights::default();
        Scorer {
            profile: &p,
            discovery: &Discovery::default(),
            weights: &w,
            affinity: &Affinity::default(),
            stack,
            now: now(),
        }
        .score(o)
    }

    #[test]
    fn your_stack_raises_matching_items_and_says_why() {
        let stack = stack_profile();
        let mut o = opp("Rust backend internship", Category::Job);
        o.summary = Some("Services in Rust and Postgres. Remote.".into());
        o.modality = Modality::Online;
        let with = score_stack(&o, Some(&stack));
        let without = score_stack(&o, None);
        // Rust: 12 + 2 (active); PostgreSQL: 8. Twice, being a job.
        assert_eq!(with.score - without.score, 44);
        let mut event = o.clone();
        event.category = Category::Meetup;
        assert_eq!(
            score_stack(&event, Some(&stack)).score - score_stack(&event, None).score,
            22
        );
        let reason = with
            .reasons
            .iter()
            .find(|r| r.text.starts_with("Matches your projects"))
            .unwrap();
        assert_eq!(
            reason.text,
            "Matches your projects: Rust (predominant, active: sentri, api); \
             PostgreSQL (recurrent: sentri, api)"
        );
        assert!(with.personal);
        assert_eq!(
            with.summary().as_deref(),
            Some("Match: Rust + PostgreSQL + Remote")
        );
        assert_eq!(
            without.summary(),
            None,
            "place alone is not a personal match"
        );
    }

    #[test]
    fn a_remote_internship_abroad_can_match_and_a_local_item_alone_does_not() {
        let stack = stack_profile();
        let mut remote = opp("Rust internship", Category::Internship);
        remote.location = Some("Berlin, Germany".into());
        remote.modality = Modality::Online;
        remote.eligibility = Eligibility::Open;
        let r = score_stack(&remote, Some(&stack));
        assert!(r.personal, "your stack, wherever it is");
        assert_eq!(r.summary().as_deref(), Some("Match: Rust + Remote"));

        let mut local = opp("Pottery meetup", Category::Meetup);
        local.location = Some("Cusco, Peru".into());
        let r = score_stack(&local, Some(&stack));
        assert!(
            r.reasons
                .iter()
                .any(|x| x.text == "Takes place in your city")
        );
        assert!(!r.personal, "being close is not a match with you");
        assert_eq!(r.summary(), None);
    }

    #[test]
    fn the_stack_counts_three_technologies_at_most_and_whole_words_only() {
        let stack = stack_profile();
        let o = opp(
            "Rust, Postgres, TypeScript and Docker workshop",
            Category::Course,
        );
        let r = score_stack(&o, Some(&stack));
        let base = score_stack(&o, None).score;
        assert_eq!(r.score - base, 24, "14 + 8 + 4 = 26, capped at 24");
        let o = opp("Trusted rusty containers", Category::Course);
        assert_eq!(
            score_stack(&o, Some(&stack)).score,
            score_stack(&o, None).score
        );
    }

    #[test]
    fn one_pass_term_search_matches_contains_term() {
        let keywords = [
            "ai",
            "ai hackathon",
            "a",
            "machine learning",
            "rust",
            "c++",
            "perú",
            "año",
            "AI",
            "",
            "learning",
            "10+ years",
        ];
        let haystacks = [
            "ai hackathon in cusco",
            "he said hello to the main ai",
            "machine learningmachine learning",
            "rust, rustacean and trust",
            "c++ and c++20",
            "lima, perú. perúano",
            "año nuevo; mañana",
            "need 10+ years of rust",
            "a",
            "",
            "aaa a-a",
        ];
        let mut builder = TermsBuilder::default();
        let ids: Vec<Option<usize>> = keywords.iter().map(|k| builder.add(k)).collect();
        let terms = builder.build();
        for haystack in haystacks {
            let found = terms.find(haystack);
            for (keyword, id) in keywords.iter().zip(&ids) {
                let expected = contains_term(haystack, &keyword.to_lowercase());
                let got = id.is_some_and(|i| found[i]);
                assert_eq!(got, expected, "{keyword:?} in {haystack:?}");
            }
        }
    }

    #[test]
    fn interest_match_is_explained() {
        let o = opp("AI Hackathon", Category::Hackathon);
        let r = score(&o, &Affinity::default());
        assert_eq!(r.score, 6 * 3 + 4 * 3);
        assert!(r.reasons.iter().any(|x| x.text.contains("'AI' (ai)")));
    }

    #[test]
    fn local_and_travel_rank_higher() {
        let mut local = opp("Meetup", Category::Meetup);
        local.location = Some("Cusco, Perú".into());
        let mut national = opp("Meetup", Category::Meetup);
        national.location = Some("Lima, Perú".into());
        let base = Affinity::default();
        assert_eq!(score(&local, &base).score, 45);
        assert_eq!(score(&national, &base).score, 8);

        let mut travel = opp("Fellowship", Category::Fellowship);
        travel.perks.travel_covered = Some(true);
        assert_eq!(score(&travel, &base).score, 12);
    }

    #[test]
    fn scope_preferences_only_add_points() {
        let mut local = opp("Meetup", Category::Meetup);
        local.location = Some("Cusco, Perú".into());
        let mut abroad = opp("Summit", Category::Meetup);
        abroad.location = Some("Berlin, Germany".into());
        let mut online = opp("Webinar", Category::Meetup);
        online.location = Some("Online".into());
        let base = Affinity::default();
        let all = Discovery::default();
        assert_eq!(score_with(&abroad, &base, &all).score, 4);
        assert!(
            score_with(&abroad, &base, &all)
                .reasons
                .iter()
                .any(|r| r.text.contains("International"))
        );
        assert_eq!(
            score_with(&online, &base, &all).score,
            0,
            "online is not abroad"
        );

        let national_only = Discovery {
            local: false,
            international: false,
            ..Discovery::default()
        };
        assert_eq!(
            score_with(&local, &base, &national_only).score,
            8,
            "the city still counts as your country"
        );
        assert_eq!(score_with(&abroad, &base, &national_only).score, 0);

        let nothing = Discovery {
            local: false,
            national: false,
            international: false,
            regional: false,
            remote: false,
            ..Discovery::default()
        };
        assert_eq!(score_with(&local, &base, &nothing).score, 0);

        let mut closed = abroad.clone();
        closed.eligibility = Eligibility::NotEligible;
        assert!(
            !score_with(&closed, &base, &all)
                .reasons
                .iter()
                .any(|r| r.text.contains("International"))
        );
    }

    fn job(location: Option<&str>, modality: Modality, work_from: &[&str]) -> Opportunity {
        let mut o = opp(
            &format!("Engineer {location:?} {work_from:?}"),
            Category::Other,
        );
        o.location = location.map(str::to_owned);
        o.modality = modality;
        o.work_from = work_from.iter().map(|w| (*w).to_owned()).collect();
        o
    }

    /// Scores without modality preferences, so only geography differs.
    fn geo_score(o: &Opportunity, discovery: &Discovery) -> i32 {
        let p = Profile {
            preferred_modalities: Vec::new(),
            ..profile()
        };
        let w = Weights::default();
        Scorer {
            profile: &p,
            discovery,
            weights: &w,
            affinity: &Affinity::default(),
            stack: None,
            now: now(),
        }
        .score(o)
        .score
    }

    #[test]
    fn cusco_and_peru_come_first_without_hiding_the_world() {
        let d = Discovery::default();
        let cusco = job(Some("Cusco, Perú"), Modality::InPerson, &[]);
        let lima = job(Some("Lima, Peru"), Modality::InPerson, &[]);
        let bogota = job(Some("Bogotá, Colombia"), Modality::InPerson, &[]);
        let remote = job(None, Modality::Online, &["Americas", "LATAM"]);
        let berlin = job(Some("Berlin, Germany"), Modality::Hybrid, &[]);
        let scores: Vec<i32> = [&cusco, &lima, &bogota, &remote, &berlin]
            .iter()
            .map(|o| geo_score(o, &d))
            .collect();
        assert!(
            scores.windows(2).all(|w| w[0] > w[1]),
            "Cusco > Peru > Latin America > remote open to you > abroad: {scores:?}"
        );
        assert!(scores.iter().all(|s| *s > 0), "{scores:?}");
    }

    #[test]
    fn remote_jobs_restricted_to_other_countries_are_not_global() {
        let d = Discovery::default();
        let usa_only = job(None, Modality::Online, &["USA"]);
        let r = score_with(&usa_only, &Affinity::default(), &d);
        assert!(r.reasons.iter().any(|x| x.text == "Only open to USA"));
        assert!(!r.reasons.iter().any(|x| x.text.contains("Remote and open")));
        assert!(r.score < 0);

        let worldwide = job(None, Modality::Online, &["Worldwide"]);
        let r = score_with(&worldwide, &Affinity::default(), &d);
        assert!(r.reasons.iter().any(|x| x.text.contains("Remote and open")));

        let unknown = job(None, Modality::Online, &[]);
        let r = score_with(&unknown, &Affinity::default(), &d);
        assert!(
            !r.reasons.iter().any(|x| x.text.contains("Remote and open")),
            "no published locations: eligibility stays unknown"
        );

        let no_location = job(None, Modality::Unknown, &["LATAM"]);
        assert!(
            !score_with(&no_location, &Affinity::default(), &d)
                .reasons
                .iter()
                .any(|x| x.text.contains("Remote")),
            "missing location does not make a job remote"
        );
    }

    #[test]
    fn region_and_remote_scopes_can_be_switched_off() {
        let bogota = job(Some("Bogotá, Colombia"), Modality::InPerson, &[]);
        let remote = job(None, Modality::Online, &["LATAM"]);
        let off = Discovery {
            regional: false,
            remote: false,
            international: false,
            ..Discovery::default()
        };
        assert_eq!(geo_score(&bogota, &off), 0);
        assert_eq!(geo_score(&remote, &off), 0);
        assert!(geo_score(&bogota, &Discovery::default()) > 0);
    }

    #[test]
    fn followed_countries_and_regions_add_points() {
        let madrid = job(Some("Madrid, España"), Modality::InPerson, &[]);
        let tokyo = job(Some("Tokyo, Japan"), Modality::InPerson, &[]);
        let base = geo_score(&madrid, &Discovery::default());
        let follow = Discovery {
            countries: vec!["es".into()],
            regions: vec![Region::Asia],
            ..Discovery::default()
        };
        assert_eq!(
            geo_score(&madrid, &follow),
            base + Weights::default().preferred_country
        );
        assert_eq!(
            geo_score(&tokyo, &follow),
            geo_score(&tokyo, &Discovery::default()) + Weights::default().preferred_region
        );
        let world = job(None, Modality::Online, &["Worldwide"]);
        assert_eq!(
            geo_score(&world, &follow),
            geo_score(&world, &Discovery::default()),
            "worldwide is not a followed place"
        );
    }

    #[test]
    fn chosen_topics_raise_relevance_with_a_reason() {
        let hack = opp("Build night", Category::Hackathon);
        let job = opp("Backend role", Category::Job);
        let discovery = Discovery {
            topics: vec![crate::Topic::Hackathons],
            ..Discovery::default()
        };
        let base = Affinity::default();
        let r = score_with(&hack, &base, &discovery);
        assert!(
            r.reasons
                .iter()
                .any(|x| x.text == "Matches your interest in Hackathons")
        );
        assert_eq!(
            r.score,
            score(&hack, &base).score + Weights::default().topic
        );
        assert_eq!(score_with(&job, &base, &discovery).score, 0);
    }

    #[test]
    fn jobs_for_your_level_beat_better_matching_ones_far_from_it() {
        let mut p = profile();
        p.level = crate::Level::Junior;
        p.avoid_keywords.clear();
        let (discovery, weights, affinity) = (
            Discovery::default(),
            Weights::default(),
            Affinity::default(),
        );
        let scorer = Scorer {
            profile: &p,
            discovery: &discovery,
            weights: &weights,
            affinity: &affinity,
            stack: None,
            now: now(),
        };
        let job = |title: &str| {
            let mut o = opp("Item", Category::Job);
            o.title = title.into();
            o.category = Category::Job;
            scorer.score(&o)
        };
        let junior = job("Junior Developer");
        assert!(
            junior
                .reasons
                .iter()
                .any(|r| r.text == "Asks for your level (junior)")
        );
        let senior = job("Senior AI Developer, machine learning");
        assert!(
            senior
                .reasons
                .iter()
                .any(|r| r.text == "Asks for senior; you are junior")
        );
        assert!(junior.score > senior.score);
        let mid = job("Mid-level Developer");
        assert!(!mid.reasons.iter().any(|r| r.text.starts_with("Asks for")));
        let mut event = opp("Item", Category::Job);
        event.title = "Senior developers meetup".into();
        event.category = Category::Meetup;
        assert!(
            !scorer
                .score(&event)
                .reasons
                .iter()
                .any(|r| r.text.starts_with("Asks for"))
        );
    }

    #[test]
    fn in_person_events_favor_home_and_sink_abroad() {
        let at = |place: &str, country: &str| {
            let mut o = opp("Item", Category::Job);
            o.category = Category::Meetup;
            o.modality = Modality::InPerson;
            o.location = Some(place.into());
            o.country = Some(country.into());
            score(&o, &Affinity::default())
        };
        let cusco = at("Cuzco", "Peru");
        assert!(
            cusco
                .reasons
                .iter()
                .any(|r| r.text == "Takes place in your city"),
            "either spelling is home"
        );
        let lima = at("Lima", "Peru");
        let berlin = at("Berlin", "Germany");
        assert!(cusco.score > lima.score + 30);
        assert!(lima.score > berlin.score);
        assert!(berlin.reasons.iter().any(|r| r.points == -20));
    }

    #[test]
    fn an_event_without_a_place_may_name_your_city_in_the_title() {
        let points = |title: &str, category, location: Option<&str>| {
            let mut o = opp(title, category);
            o.location = location.map(str::to_owned);
            score(&o, &Affinity::default()).score
        };
        let named = points("Hackaton Cusco 2026", Category::Hackathon, None);
        assert_eq!(
            named - points("Hackaton 2026", Category::Hackathon, None),
            45
        );
        // A stated place wins, and only events count.
        let elsewhere = points(
            "Hackaton Cusco 2026",
            Category::Hackathon,
            Some("Lima, Peru"),
        );
        assert!(elsewhere < named);
        assert_eq!(
            points("Cusco stack developer", Category::Job, None),
            points("Stack developer", Category::Job, None)
        );
    }

    #[test]
    fn past_events_sink_below_the_ones_still_ahead() {
        let on = |start: i64, end: Option<i64>| {
            let mut o = opp("Meetup", Category::Meetup);
            o.dates.starts_at = Some(now() + Duration::hours(start));
            o.dates.ends_at = end.map(|h| now() + Duration::hours(h));
            score(&o, &Affinity::default()).score
        };
        assert_eq!(on(-72, None), -100);
        assert_eq!(on(-5, Some(-2)), -100);
        assert_eq!(on(-2, Some(3)), 0, "still running");
        assert_eq!(on(-3, None), 0, "it may still be running");
        assert_eq!(on(48, None), 0);
        let mut course = opp("Course", Category::Course);
        course.dates.starts_at = Some(now() - Duration::days(30));
        assert_eq!(score(&course, &Affinity::default()).score, 0);
    }

    #[test]
    fn deadlines_and_avoided_terms() {
        let mut soon = opp("Call", Category::Call);
        soon.dates.deadline = Some(now() + Duration::days(3));
        assert_eq!(score(&soon, &Affinity::default()).score, 10);

        let mut passed = opp("Call", Category::Call);
        passed.dates.deadline = Some(now() - Duration::days(1));
        assert_eq!(score(&passed, &Affinity::default()).score, -40);

        let senior = opp("Senior Engineer", Category::Job);
        assert_eq!(score(&senior, &Affinity::default()).score, -20);
    }

    #[test]
    fn learns_from_interactions() {
        let mut liked = opp("Rust course", Category::Course);
        liked.tags = vec!["rust".into()];
        let saved = InteractionState::default().apply(Action::Set(Flag::Saved), now());
        let mut dismissed_job = opp("Job", Category::Job);
        dismissed_job.tags = vec!["php".into()];
        let dismissed = InteractionState::default().apply(Action::Set(Flag::Dismissed), now());

        let affinity = Affinity::learn([(&liked, &saved), (&dismissed_job, &dismissed)]);

        let mut candidate = opp("Another Rust course", Category::Course);
        candidate.tags = vec!["rust".into()];
        assert!(score(&candidate, &affinity).score > 0);

        let job = opp("PHP job", Category::Job);
        assert!(score(&job, &affinity).score < 0);
    }

    #[test]
    fn all_day_deadlines_last_the_whole_day() {
        let mut today = opp("Call", Category::Call);
        today.dates.deadline = Some(crate::dates::all_day(now().date_naive()));
        assert_eq!(
            score(&today, &Affinity::default()).score,
            10,
            "still open today"
        );
    }

    #[test]
    fn fresh_news_ranks_above_old_news() {
        let mut fresh = opp("Linux news", Category::Other);
        fresh.content = crate::ContentKind::News;
        fresh.dates.published_at = Some(now() - Duration::hours(2));
        let mut old = fresh.clone();
        old.dates.published_at = Some(now() - Duration::days(30));
        let base = Affinity::default();
        assert_eq!(score(&fresh, &base).score, 12);
        assert_eq!(score(&old, &base).score, -15);
        // Opportunities are unaffected.
        let mut course = opp("Course", Category::Course);
        course.dates.published_at = Some(now() - Duration::days(30));
        assert_eq!(score(&course, &base).score, 0);
    }

    #[test]
    fn affinity_is_capped() {
        let mut o = opp("Course", Category::Course);
        o.tags = vec!["rust".into()];
        let saved = InteractionState::default()
            .apply(Action::Set(Flag::Saved), now())
            .apply(Action::Set(Flag::Liked), now());
        let items: Vec<_> = (0..50).map(|_| (o.clone(), saved)).collect();
        let affinity = Affinity::learn(items.iter().map(|(o, s)| (o, s)));
        assert_eq!(score(&o, &affinity).score, Weights::default().affinity_cap);
    }
}
