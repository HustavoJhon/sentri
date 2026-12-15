//! World regions and where an opportunity can be done from.
//!
//! Three different places are kept apart on purpose:
//!
//! - where the job or event **is** (`Opportunity::location` / `country`);
//! - where candidates may **work or apply from** (`Opportunity::work_from`,
//!   e.g. "LATAM", "USA", "Worldwide"), as the source publishes it;
//! - the company (`Opportunity::author`), whose address says nothing about
//!   either.
//!
//! A remote job that requires residence in one country is therefore not
//! "global": [`Reach`] reads the published list and [`eligibility`] only
//! says "open" when the list includes the user's country, its region or the
//! whole world. Mentions of time zones ("USA timezones") describe working
//! hours, not residence, and are ignored. Nothing here guesses: an empty or
//! unreadable list stays unknown.

use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::profile::contains_term;
use crate::{Eligibility, Opportunity, ParseError, country};

/// A large world region, used for relevance and filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Region {
    /// Latin America and the Caribbean (Mexico included).
    #[serde(rename = "latam")]
    LatinAmerica,
    /// United States, Canada and nearby territories.
    NorthAmerica,
    Europe,
    /// Asia, including the Middle East and Central Asia.
    Asia,
    Africa,
    Oceania,
}

impl Region {
    pub const ALL: [Self; 6] = [
        Self::LatinAmerica,
        Self::NorthAmerica,
        Self::Europe,
        Self::Asia,
        Self::Africa,
        Self::Oceania,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LatinAmerica => "latam",
            Self::NorthAmerica => "north_america",
            Self::Europe => "europe",
            Self::Asia => "asia",
            Self::Africa => "africa",
            Self::Oceania => "oceania",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::LatinAmerica => "Latin America",
            Self::NorthAmerica => "North America",
            Self::Europe => "Europe",
            Self::Asia => "Asia",
            Self::Africa => "Africa",
            Self::Oceania => "Oceania",
        }
    }

    const fn members(self) -> &'static [&'static str] {
        match self {
            Self::LatinAmerica => LATAM,
            Self::NorthAmerica => NORTH_AMERICA,
            Self::Europe => EUROPE,
            Self::Asia => ASIA,
            Self::Africa => AFRICA,
            Self::Oceania => OCEANIA,
        }
    }

    /// Region of an ISO alpha-2 country code, in any letter case.
    pub fn of(code: &str) -> Option<Self> {
        let code = country::normalize_code(code)?;
        Self::ALL.into_iter().find(|r| r.members().contains(&code))
    }
}

impl fmt::Display for Region {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for Region {
    type Err = ParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let needle = s.trim().to_lowercase().replace([' ', '-'], "_");
        Self::ALL
            .into_iter()
            .find(|r| r.as_str() == needle || r.label().to_lowercase().replace(' ', "_") == needle)
            .or(match needle.as_str() {
                "latin_america_and_the_caribbean" | "latinoamérica" | "latinoamerica" => {
                    Some(Self::LatinAmerica)
                }
                _ => None,
            })
            .ok_or_else(|| ParseError::new("region", s))
    }
}

const LATAM: &[&str] = &[
    "AG", "AI", "AR", "AW", "BB", "BL", "BO", "BQ", "BR", "BS", "BZ", "CL", "CO", "CR", "CU", "CW",
    "DM", "DO", "EC", "FK", "GD", "GF", "GP", "GT", "GY", "HN", "HT", "JM", "KN", "KY", "LC", "MF",
    "MQ", "MS", "MX", "NI", "PA", "PE", "PR", "PY", "SR", "SV", "SX", "TC", "TT", "UY", "VC", "VE",
    "VG", "VI",
];
const NORTH_AMERICA: &[&str] = &["BM", "CA", "GL", "PM", "UM", "US"];
const EUROPE: &[&str] = &[
    "AD", "AL", "AT", "AX", "BA", "BE", "BG", "BY", "CH", "CY", "CZ", "DE", "DK", "EE", "ES", "FI",
    "FO", "FR", "GB", "GG", "GI", "GR", "HR", "HU", "IE", "IM", "IS", "IT", "JE", "LI", "LT", "LU",
    "LV", "MC", "MD", "ME", "MK", "MT", "NL", "NO", "PL", "PT", "RO", "RS", "RU", "SE", "SI", "SJ",
    "SK", "SM", "UA", "VA",
];
const ASIA: &[&str] = &[
    "AE", "AF", "AM", "AZ", "BD", "BH", "BN", "BT", "CC", "CN", "CX", "GE", "HK", "ID", "IL", "IN",
    "IO", "IQ", "IR", "JO", "JP", "KG", "KH", "KP", "KR", "KW", "KZ", "LA", "LB", "LK", "MM", "MN",
    "MO", "MV", "MY", "NP", "OM", "PH", "PK", "PS", "QA", "SA", "SG", "SY", "TH", "TJ", "TL", "TM",
    "TR", "TW", "UZ", "VN", "YE",
];
const AFRICA: &[&str] = &[
    "AO", "BF", "BI", "BJ", "BW", "CD", "CF", "CG", "CI", "CM", "CV", "DJ", "DZ", "EG", "EH", "ER",
    "ET", "GA", "GH", "GM", "GN", "GQ", "GW", "KE", "KM", "LR", "LS", "LY", "MA", "MG", "ML", "MR",
    "MU", "MW", "MZ", "NA", "NE", "NG", "RE", "RW", "SC", "SD", "SH", "SL", "SN", "SO", "SS", "ST",
    "SZ", "TD", "TG", "TN", "TZ", "UG", "YT", "ZA", "ZM", "ZW",
];
const OCEANIA: &[&str] = &[
    "AS", "AU", "CK", "FJ", "FM", "GU", "HM", "KI", "MH", "MP", "NC", "NF", "NR", "NU", "NZ", "PF",
    "PG", "PN", "PW", "SB", "TK", "TO", "TV", "VU", "WF", "WS",
];

/// Words that mean "from anywhere".
pub const WORLDWIDE: &[&str] = &[
    "worldwide",
    "anywhere",
    "global",
    "world",
    "todo el mundo",
    "cualquier país",
    "cualquier pais",
];

/// Region names as sources write them, in English and Spanish.
const REGION_TERMS: &[(&str, &[Region])] = &[
    ("latam", &[Region::LatinAmerica]),
    ("latin america", &[Region::LatinAmerica]),
    ("latinoamérica", &[Region::LatinAmerica]),
    ("latinoamerica", &[Region::LatinAmerica]),
    ("américa latina", &[Region::LatinAmerica]),
    ("america latina", &[Region::LatinAmerica]),
    ("south america", &[Region::LatinAmerica]),
    ("sudamérica", &[Region::LatinAmerica]),
    ("sudamerica", &[Region::LatinAmerica]),
    ("central america", &[Region::LatinAmerica]),
    ("centroamérica", &[Region::LatinAmerica]),
    ("caribbean", &[Region::LatinAmerica]),
    ("caribe", &[Region::LatinAmerica]),
    ("americas", &[Region::LatinAmerica, Region::NorthAmerica]),
    ("north america", &[Region::NorthAmerica]),
    ("norteamérica", &[Region::NorthAmerica]),
    ("europe", &[Region::Europe]),
    ("europa", &[Region::Europe]),
    ("european union", &[Region::Europe]),
    ("eu", &[Region::Europe]),
    ("eea", &[Region::Europe]),
    ("emea", &[Region::Europe, Region::Africa, Region::Asia]),
    ("middle east", &[Region::Asia]),
    ("asia", &[Region::Asia]),
    ("apac", &[Region::Asia, Region::Oceania]),
    ("asia pacific", &[Region::Asia, Region::Oceania]),
    ("africa", &[Region::Africa]),
    ("áfrica", &[Region::Africa]),
    ("oceania", &[Region::Oceania]),
];

/// A segment about working hours, not residence.
const TIME_ZONE_TERMS: &[&str] = &[
    "timezone",
    "timezones",
    "time zone",
    "time zones",
    "utc",
    "gmt",
    "hours",
    "horario",
];

/// Places whose name contains a country's name without being that country.
const NOT_COUNTRIES: &[&str] = &["new mexico", "new jersey", "new south wales"];

/// Every country name, longest first, so "Papua New Guinea" wins over
/// "Guinea" and "South Sudan" over "Sudan".
fn country_names() -> &'static [(String, &'static str)] {
    static NAMES: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<(String, &'static str)> = country::codes()
            .flat_map(|code| {
                country::names(code)
                    .into_iter()
                    .map(move |n| (n.to_lowercase(), code))
            })
            .collect();
        names.sort_by_key(|(name, _)| std::cmp::Reverse(name.chars().count()));
        names
    })
}

/// Blanks out `needle` wherever it appears as a whole term.
fn blank(haystack: &mut String, needle: &str) -> bool {
    let mut found = false;
    while contains_term(haystack, needle) {
        let Some(start) = haystack.match_indices(needle).find_map(|(i, _)| {
            let end = i + needle.len();
            let before = haystack[..i]
                .chars()
                .next_back()
                .is_none_or(|c| !c.is_alphanumeric());
            let after = haystack[end..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric());
            (before && after).then_some(i)
        }) else {
            break;
        };
        haystack.replace_range(start..start + needle.len(), &" ".repeat(needle.len()));
        found = true;
    }
    found
}

/// Places named in a list such as `["Americas, LATAM", "USA timezones"]`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reach {
    pub worldwide: bool,
    pub regions: Vec<Region>,
    /// ISO alpha-2 codes.
    pub countries: Vec<&'static str>,
}

impl Reach {
    /// Reads every place named in `places`. Segments about time zones or
    /// working hours are skipped.
    pub fn parse<'a>(places: impl IntoIterator<Item = &'a str>) -> Self {
        let mut reach = Self::default();
        for place in places {
            for segment in place.split([',', ';', '/', '|', '\n', '(', ')']) {
                reach.read_segment(&segment.trim().to_lowercase());
            }
        }
        reach
    }

    fn read_segment(&mut self, segment: &str) {
        if segment.is_empty() || TIME_ZONE_TERMS.iter().any(|t| contains_term(segment, t)) {
            return;
        }
        if WORLDWIDE.iter().any(|t| contains_term(segment, t)) {
            self.worldwide = true;
        }
        let mut rest = segment.to_owned();
        for phrase in NOT_COUNTRIES {
            blank(&mut rest, phrase);
        }
        for (name, code) in country_names() {
            if blank(&mut rest, name) && !self.countries.contains(code) {
                self.countries.push(code);
            }
        }
        for (term, regions) in REGION_TERMS {
            if contains_term(&rest, term) {
                for region in *regions {
                    if !self.regions.contains(region) {
                        self.regions.push(*region);
                    }
                }
            }
        }
    }

    /// Whether nothing recognizable was named.
    pub fn is_empty(&self) -> bool {
        !self.worldwide && self.regions.is_empty() && self.countries.is_empty()
    }

    /// Whether someone in `code` is included: the whole world, the country
    /// itself or its region.
    pub fn includes(&self, code: &str) -> bool {
        let Some(code) = country::normalize_code(code) else {
            return false;
        };
        self.worldwide
            || self.countries.contains(&code)
            || Region::of(code).is_some_and(|r| self.regions.contains(&r))
    }

    /// Whether the list covers some part of `region`.
    pub fn touches(&self, region: Region) -> bool {
        self.worldwide
            || self.regions.contains(&region)
            || self.countries.iter().any(|c| Region::of(c) == Some(region))
    }
}

/// Whether someone living in `home` (ISO alpha-2) may take an opportunity
/// open to `reach`. Unknown when either side is unknown.
pub fn eligibility(reach: &Reach, home: Option<&str>) -> Eligibility {
    match home.and_then(country::normalize_code) {
        Some(_) if reach.is_empty() => Eligibility::Unknown,
        Some(home) if reach.includes(home) => Eligibility::Open,
        Some(_) => Eligibility::NotEligible,
        None => Eligibility::Unknown,
    }
}

/// Where the opportunity itself takes place (location and country fields).
pub fn located(o: &Opportunity) -> Reach {
    Reach::parse(
        [o.location.as_deref(), o.country.as_deref()]
            .into_iter()
            .flatten(),
    )
}

/// Where candidates may work or apply from, as published.
pub fn work_reach(o: &Opportunity) -> Reach {
    Reach::parse(o.work_from.iter().map(String::as_str))
}

/// Eligibility the source stated, or the one derived from `work_from`.
pub fn effective_eligibility(o: &Opportunity, home: Option<&str>) -> Eligibility {
    if o.eligibility == Eligibility::Unknown {
        eligibility(&work_reach(o), home)
    } else {
        o.eligibility
    }
}

/// Geographic filter: the opportunity takes place in, or is open to, one of
/// `countries` (ISO alpha-2) or `regions`. Empty filters match everything.
pub fn matches(o: &Opportunity, countries: &[String], regions: &[Region]) -> bool {
    if countries.is_empty() && regions.is_empty() {
        return true;
    }
    let here = located(o);
    let open = work_reach(o);
    let country_hit = countries.iter().any(|c| {
        country::normalize_code(c).is_some_and(|c| here.countries.contains(&c) || open.includes(c))
    });
    country_hit
        || regions
            .iter()
            .any(|r| (here.touches(*r) && !here.worldwide) || open.touches(*r))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanonicalUrl, SourceKind};

    fn reach(text: &str) -> Reach {
        Reach::parse([text])
    }

    fn job(location: Option<&str>, work_from: &[&str]) -> Opportunity {
        let url = CanonicalUrl::parse("https://jobs.example/1").unwrap();
        let mut o = Opportunity::new(
            SourceKind::Manual,
            "m",
            url.as_str(),
            &url,
            "Job",
            chrono::Utc::now(),
        );
        o.location = location.map(str::to_owned);
        o.work_from = work_from.iter().map(|s| (*s).to_owned()).collect();
        o
    }

    #[test]
    fn every_inhabited_country_has_one_region() {
        let uninhabited = ["AQ", "BV", "GS", "TF"];
        for code in country::codes() {
            let regions: Vec<Region> = Region::ALL
                .into_iter()
                .filter(|r| r.members().contains(&code))
                .collect();
            if uninhabited.contains(&code) {
                assert!(regions.is_empty(), "{code}");
            } else {
                assert_eq!(regions.len(), 1, "{code} is in {regions:?}");
            }
        }
        assert_eq!(Region::of("pe"), Some(Region::LatinAmerica));
        assert_eq!(Region::of("MX"), Some(Region::LatinAmerica));
        assert_eq!(Region::of("US"), Some(Region::NorthAmerica));
        assert_eq!(Region::of("DE"), Some(Region::Europe));
        assert_eq!(Region::of("JP"), Some(Region::Asia));
        assert_eq!(Region::of("XX"), None);
    }

    #[test]
    fn regions_round_trip() {
        for r in Region::ALL {
            assert_eq!(r.as_str().parse::<Region>().unwrap(), r);
            assert_eq!(r.label().parse::<Region>().unwrap(), r);
            let json = serde_json::to_string(&r).unwrap();
            assert_eq!(json, format!("\"{}\"", r.as_str()));
        }
        assert_eq!("Latinoamérica".parse(), Ok(Region::LatinAmerica));
        assert!("Narnia".parse::<Region>().is_err());
    }

    #[test]
    fn reads_published_candidate_locations() {
        let r = reach("Americas, LATAM, Canada, USA timezones");
        assert!(!r.worldwide);
        assert_eq!(r.countries, ["CA"], "USA appears only as a time zone");
        assert!(r.regions.contains(&Region::LatinAmerica));
        assert!(r.includes("PE"));

        let r = reach("Europe, EMEA, Germany, European timezones");
        assert_eq!(r.countries, ["DE"]);
        assert!(!r.includes("PE"));
        assert!(r.includes("FR"));

        let usa = reach("USA");
        assert_eq!(usa.countries, ["US"]);
        assert!(!usa.includes("PE"));

        assert!(reach("Worldwide").includes("PE"));
        assert!(reach("Anywhere in the world").worldwide);
        assert!(reach("Remoto desde cualquier país").worldwide);
    }

    #[test]
    fn longer_names_and_states_are_not_mistaken_for_countries() {
        assert_eq!(reach("Papua New Guinea").countries, ["PG"]);
        assert_eq!(reach("South Sudan").countries, ["SS"]);
        assert_eq!(
            reach("Albuquerque, New Mexico").countries,
            Vec::<&str>::new()
        );
        assert_eq!(reach("Newark, New Jersey, USA").countries, ["US"]);
        assert_eq!(reach("Lima, Perú").countries, ["PE"]);
        assert_eq!(reach("Ciudad de México").countries, ["MX"]);
        assert!(reach("").is_empty());
        assert!(
            reach("Remote").is_empty(),
            "remote says nothing about where"
        );
    }

    #[test]
    fn eligibility_is_only_open_when_the_list_includes_you() {
        let pe = Some("PE");
        assert_eq!(eligibility(&reach("LATAM"), pe), Eligibility::Open);
        assert_eq!(eligibility(&reach("Peru, Chile"), pe), Eligibility::Open);
        assert_eq!(eligibility(&reach("Worldwide"), pe), Eligibility::Open);
        assert_eq!(eligibility(&reach("USA"), pe), Eligibility::NotEligible);
        assert_eq!(eligibility(&reach("Europe"), pe), Eligibility::NotEligible);
        assert_eq!(
            eligibility(&reach("US timezones"), pe),
            Eligibility::Unknown,
            "a time zone is not a residence requirement"
        );
        assert_eq!(eligibility(&reach("USA"), None), Eligibility::Unknown);
    }

    #[test]
    fn stated_eligibility_wins_over_the_derived_one() {
        let mut o = job(None, &["USA"]);
        assert_eq!(
            effective_eligibility(&o, Some("PE")),
            Eligibility::NotEligible
        );
        o.eligibility = Eligibility::Open;
        assert_eq!(effective_eligibility(&o, Some("PE")), Eligibility::Open);
    }

    #[test]
    fn filters_match_where_it_is_or_who_may_apply() {
        let lima = job(Some("Lima, Peru"), &[]);
        let berlin = job(Some("Berlin, Germany"), &[]);
        let latam = job(None, &["LATAM"]);
        let usa_only = job(None, &["USA"]);
        let world = job(None, &["Worldwide"]);
        let unknown = job(None, &[]);
        let pe = ["PE".to_owned()];
        assert!(matches(&lima, &pe, &[]));
        assert!(matches(&latam, &pe, &[]));
        assert!(matches(&world, &pe, &[]));
        assert!(!matches(&usa_only, &pe, &[]));
        assert!(!matches(&berlin, &pe, &[]));
        assert!(!matches(&unknown, &pe, &[]));

        let europe = [Region::Europe];
        assert!(matches(&berlin, &[], &europe));
        assert!(matches(&world, &[], &europe));
        assert!(!matches(&lima, &[], &europe));
        assert!(!matches(&latam, &[], &europe));

        for o in [&lima, &berlin, &latam, &usa_only, &world, &unknown] {
            assert!(matches(o, &[], &[]), "no filter shows the whole world");
        }
    }
}
