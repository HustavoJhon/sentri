//! Activity states with fixed, visible criteria, and growth measured
//! between stored snapshots.
//!
//! SENTRI never says a project is "finished", "abandoned" or N % done: it
//! only reports what the dates and counters show.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

use super::repo::{Repo, Snapshot};

/// Pushed within this many days: active.
pub const ACTIVE_DAYS: i64 = 30;
/// Pushed within this many days (and not active): occasional.
pub const OCCASIONAL_DAYS: i64 = 180;
/// Created within this many days: new.
pub const NEW_DAYS: i64 = 90;
/// Growth needs snapshots at least this far apart.
pub const MIN_HISTORY_DAYS: i64 = 7;
/// Growth compares against the oldest snapshot within this window.
pub const GROWTH_WINDOW_DAYS: i64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Active,
    Occasional,
    Inactive,
    Archived,
}

impl Activity {
    pub const ALL: [Self; 4] = [
        Self::Active,
        Self::Occasional,
        Self::Inactive,
        Self::Archived,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Occasional => "occasional",
            Self::Inactive => "no recent activity",
            Self::Archived => "archived",
        }
    }

    /// The rule, as shown to the user.
    pub const fn criteria(self) -> &'static str {
        match self {
            Self::Active => "pushed in the last 30 days",
            Self::Occasional => "last push 31–180 days ago",
            Self::Inactive => "no push for more than 180 days",
            Self::Archived => "archived on GitHub (read-only)",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "active" | "activo" => Some(Self::Active),
            "occasional" | "ocasional" | "quiet" => Some(Self::Occasional),
            "inactive" | "stale" | "inactivo" => Some(Self::Inactive),
            "archived" | "archivado" => Some(Self::Archived),
            _ => None,
        }
    }

    /// Classifies by GitHub's archived flag, then by the last push.
    pub fn of(repo: &Repo, now: DateTime<Utc>) -> Self {
        if repo.archived {
            return Self::Archived;
        }
        match repo.last_push().map(|t| (now - t).num_days()) {
            Some(days) if days <= ACTIVE_DAYS => Self::Active,
            Some(days) if days <= OCCASIONAL_DAYS => Self::Occasional,
            _ => Self::Inactive,
        }
    }
}

/// Created recently (see [`NEW_DAYS`]).
pub fn is_new(repo: &Repo, now: DateTime<Utc>) -> bool {
    repo.created_at
        .is_some_and(|c| now - c <= Duration::days(NEW_DAYS))
}

/// Days since the last push.
pub fn days_since_push(repo: &Repo, now: DateTime<Utc>) -> Option<i64> {
    repo.last_push().map(|t| (now - t).num_days().max(0))
}

/// Change of the counters between two snapshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Growth {
    pub stars: i64,
    pub forks: i64,
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl Growth {
    pub fn days(&self) -> i64 {
        (self.to - self.from).num_days()
    }

    pub const fn is_growing(&self) -> bool {
        self.stars > 0 || self.forks > 0
    }
}

fn signed(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

/// Growth over the last [`GROWTH_WINDOW_DAYS`], or `None` while there is
/// less than [`MIN_HISTORY_DAYS`] of history (nothing is extrapolated).
/// `snapshots` must be oldest first.
pub fn growth(snapshots: &[Snapshot], today: NaiveDate) -> Option<Growth> {
    let latest = snapshots.last()?;
    let window_start = today - Duration::days(GROWTH_WINDOW_DAYS);
    let base = snapshots
        .iter()
        .find(|s| s.day >= window_start)
        .filter(|s| (latest.day - s.day).num_days() >= MIN_HISTORY_DAYS)?;
    Some(Growth {
        stars: signed(latest.stars) - signed(base.stars),
        forks: signed(latest.forks) - signed(base.forks),
        from: base.day,
        to: latest.day,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().to_utc()
    }

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    #[test]
    fn states_follow_the_documented_thresholds() {
        let now = at("2026-12-12T00:00:00Z");
        let pushed = |days: i64| Repo {
            pushed_at: Some(now - Duration::days(days)),
            ..Repo::default()
        };
        assert_eq!(Activity::of(&pushed(0), now), Activity::Active);
        assert_eq!(Activity::of(&pushed(30), now), Activity::Active);
        assert_eq!(Activity::of(&pushed(31), now), Activity::Occasional);
        assert_eq!(Activity::of(&pushed(180), now), Activity::Occasional);
        assert_eq!(Activity::of(&pushed(181), now), Activity::Inactive);
        assert_eq!(Activity::of(&Repo::default(), now), Activity::Inactive);
        let archived = Repo {
            archived: true,
            ..pushed(1)
        };
        assert_eq!(Activity::of(&archived, now), Activity::Archived);
        for (name, state) in [
            ("active", Activity::Active),
            ("occasional", Activity::Occasional),
            ("inactive", Activity::Inactive),
            ("archived", Activity::Archived),
        ] {
            assert_eq!(Activity::parse(name), Some(state));
            assert_ne!(state.criteria(), "");
        }
        assert_eq!(Activity::parse("stale"), Some(Activity::Inactive));
        assert_eq!(Activity::parse("done"), None);
    }

    #[test]
    fn new_means_created_in_the_last_90_days() {
        let now = at("2026-12-12T00:00:00Z");
        let created = |days: i64| Repo {
            created_at: Some(now - Duration::days(days)),
            ..Repo::default()
        };
        assert!(is_new(&created(90), now));
        assert!(!is_new(&created(91), now));
        assert!(!is_new(&Repo::default(), now));
    }

    #[test]
    fn growth_needs_a_week_of_history() {
        let snap = |d: &str, stars, forks| Snapshot {
            day: day(d),
            stars,
            forks,
            open_issues: 0,
        };
        let today = day("2026-12-12");
        assert_eq!(growth(&[], today), None);
        let short = [snap("2026-12-08", 10, 1), snap("2026-12-12", 12, 1)];
        assert_eq!(growth(&short, today), None, "four days is not a trend");
        let history = [
            snap("2026-10-01", 1, 0),
            snap("2026-11-20", 10, 1),
            snap("2026-12-12", 14, 3),
        ];
        let g = growth(&history, today).unwrap();
        assert_eq!(
            (g.stars, g.forks),
            (4, 2),
            "measured inside the 30-day window"
        );
        assert_eq!(g.days(), 22);
        assert!(g.is_growing());
        let flat = [snap("2026-12-01", 5, 0), snap("2026-12-12", 4, 0)];
        let g = growth(&flat, today).unwrap();
        assert_eq!(g.stars, -1);
        assert!(!g.is_growing());
    }
}
