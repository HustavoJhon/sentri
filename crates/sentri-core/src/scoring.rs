//! Transparent, rule-based relevance scoring (see ADR-0003).
//!
//! The score is the sum of rule contributions. Every contribution carries a
//! human readable reason so the UI can explain recommendations. Scores only
//! affect ordering: nothing is ever hidden for being irrelevant.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use crate::geo::{self, Region};
use crate::profile::contains_term;
use crate::{Category, Discovery, Eligibility, InteractionState, Modality, Opportunity, Profile};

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
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            interest_keyword: 6,
            interest_category: 4,
            home_city: 15,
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
        }
    }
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
        let mut affinity = Self::default();
        for (opportunity, state) in items {
            let signal = Self::signal(state);
            if signal == 0 {
                continue;
            }
            *affinity.categories.entry(opportunity.category).or_default() += signal;
            for tag in &opportunity.tags {
                *affinity.tags.entry(tag.clone()).or_default() += signal;
            }
            if opportunity.perks.offers_travel() {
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
}

impl Relevance {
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
    pub now: DateTime<Utc>,
}

impl Scorer<'_> {
    pub fn score(&self, o: &Opportunity) -> Relevance {
        let mut r = Relevance::default();
        let haystack = o.haystack();
        self.interests(o, &haystack, &mut r);
        self.topic(o, &mut r);
        self.location(o, &mut r);
        self.conditions(o, &mut r);
        self.deadline(o, &mut r);
        self.freshness(o, &mut r);
        self.avoid(&haystack, &mut r);
        self.learned(o, &mut r);
        r.reasons.sort_by_key(|reason| -reason.points.abs());
        r
    }

    fn interests(&self, o: &Opportunity, haystack: &str, r: &mut Relevance) {
        let w = self.weights;
        for interest in &self.profile.interests {
            let mult = interest.priority.multiplier();
            let hits: Vec<&str> = interest
                .keywords
                .iter()
                .map(String::as_str)
                .filter(|k| contains_term(haystack, &k.to_lowercase()))
                .collect();
            if !hits.is_empty() {
                let n = i32::try_from(hits.len().min(3)).unwrap_or(3);
                r.add(
                    w.interest_keyword * mult * n,
                    format!("Matches interest '{}' ({})", interest.name, hits.join(", ")),
                );
            }
            if interest.categories.contains(&o.category) {
                r.add(
                    w.interest_category * mult,
                    format!("{} is relevant to '{}'", o.category, interest.name),
                );
            }
        }
    }

    fn topic(&self, o: &Opportunity, r: &mut Relevance) {
        if let Some(topic) = self.discovery.topic_for(o) {
            r.add(
                self.weights.topic,
                format!("Matches your interest in {topic}"),
            );
        }
    }

    /// Geographic scope, from closest to farthest: your city, your country,
    /// your region, remote work open to you, then anywhere else open to you.
    /// Only one of those applies. Scope only adds points: switching one off
    /// withholds its bonus but never hides an item.
    fn location(&self, o: &Opportunity, r: &mut Relevance) {
        let w = self.weights;
        let d = self.discovery;
        let place = [o.location.as_deref(), o.country.as_deref()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let home = self.profile.home_code();
        let here = geo::located(o);
        let in_city = self
            .profile
            .home_city
            .as_deref()
            .is_some_and(|c| contains_term(&place, &c.trim().to_lowercase()));
        let in_country = in_city
            || self
                .profile
                .location_terms()
                .iter()
                .any(|t| contains_term(&place, t))
            || home.is_some_and(|h| here.countries.contains(&h));
        let home_region = home.and_then(Region::of);
        let in_region = !in_country
            && home_region.is_some_and(|region| here.touches(region) && !here.worldwide);
        let eligibility = geo::effective_eligibility(o, home);
        if in_city && d.local {
            r.add(w.home_city, "Takes place in your city");
        } else if in_country && d.national {
            r.add(w.home_country, "Takes place in your country");
        } else if in_region && d.regional {
            let region = home_region.map_or("your region", Region::label);
            r.add(w.home_region, format!("Takes place in {region}"));
        } else if !in_country
            && d.remote
            && o.modality == Modality::Online
            && eligibility == Eligibility::Open
        {
            r.add(w.remote_open, "Remote and open to where you live");
        } else if !in_country
            && d.international
            && is_abroad(&place, o.modality)
            && eligibility != Eligibility::NotEligible
            && !self.profile.location_terms().is_empty()
        {
            r.add(w.international, "International opportunity open to you");
        }
        self.preferred_places(o, &here, r);
        if o.modality != Modality::Unknown
            && self.profile.preferred_modalities.contains(&o.modality)
        {
            r.add(
                w.preferred_modality,
                format!("{} matches your preferred modality", o.modality),
            );
        }
    }

    /// Countries and regions the user follows besides home.
    fn preferred_places(&self, o: &Opportunity, here: &geo::Reach, r: &mut Relevance) {
        let d = self.discovery;
        let open = geo::work_reach(o);
        let country = d.countries.iter().find_map(|c| {
            let code = crate::country::normalize_code(c)?;
            (here.countries.contains(&code) || (!open.worldwide && open.countries.contains(&code)))
                .then_some(code)
        });
        if let Some(code) = country {
            let name = crate::country::name(code).unwrap_or(code);
            r.add(
                self.weights.preferred_country,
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
                self.weights.preferred_region,
                format!("In or open to {region}, a region you follow"),
            );
        }
    }

    fn conditions(&self, o: &Opportunity, r: &mut Relevance) {
        let w = self.weights;
        // Eligibility stated by the source earns the bonus. One read from the
        // published locations only penalizes a mismatch: a match is already
        // rewarded as "remote and open to where you live".
        match o.eligibility {
            Eligibility::Open => r.add(w.eligible, "Open to participants from your country"),
            Eligibility::NotEligible => r.add(w.not_eligible, "Not open to your country"),
            Eligibility::Unknown => {
                if geo::effective_eligibility(o, self.profile.home_code())
                    == Eligibility::NotEligible
                {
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
        let w = self.weights;
        let Some(deadline) = o.dates.deadline else {
            return;
        };
        let deadline = crate::dates::effective_end(deadline);
        if deadline < self.now {
            r.add(w.deadline_passed, "Deadline has passed");
        } else if deadline - self.now <= Duration::days(w.deadline_soon_days) {
            r.add(w.deadline_soon, "Deadline is coming up soon");
        }
    }

    fn freshness(&self, o: &Opportunity, r: &mut Relevance) {
        if o.content != crate::ContentKind::News {
            return;
        }
        let published = o.dates.published_at.unwrap_or(o.discovered_at);
        let age = self.now - published;
        if age <= Duration::hours(24) {
            r.add(self.weights.news_fresh, "Published in the last 24 hours");
        } else if age > Duration::days(7) {
            r.add(self.weights.news_stale, "Older than a week");
        }
    }

    fn avoid(&self, haystack: &str, r: &mut Relevance) {
        let hits: Vec<&str> = self
            .profile
            .avoid_keywords
            .iter()
            .map(String::as_str)
            .filter(|k| contains_term(haystack, &k.to_lowercase()))
            .collect();
        if !hits.is_empty() {
            r.add(
                self.weights.avoid_keyword,
                format!("Contains avoided terms ({})", hits.join(", ")),
            );
        }
    }

    fn learned(&self, o: &Opportunity, r: &mut Relevance) {
        let w = self.weights;
        let a = self.affinity;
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
            now: now(),
        }
        .score(o)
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
        assert_eq!(score(&local, &base).score, 15);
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
