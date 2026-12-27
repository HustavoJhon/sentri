//! The user's interest profile. Loaded from configuration, never hard-coded.

use serde::{Deserialize, Serialize};

use crate::{Category, Language, Level, Modality};

/// How much an interest matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    Low,
    #[default]
    Medium,
    High,
}

impl Priority {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub const fn multiplier(self) -> i32 {
        match self {
            Self::Low => 1,
            Self::Medium => 2,
            Self::High => 3,
        }
    }
}

/// One area of interest, e.g. "Artificial intelligence".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Interest {
    pub name: String,
    /// Terms matched as whole words against title, summary, tags and location.
    pub keywords: Vec<String>,
    /// Categories that are relevant for this interest.
    pub categories: Vec<Category>,
    pub priority: Priority,
}

/// Personal profile used for relevance and eligibility.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// City where in-person attendance is easy (e.g. "Cusco").
    pub home_city: Option<String>,
    /// Country of participation (e.g. "Peru"), used for eligibility.
    pub country: Option<String>,
    /// ISO 3166-1 alpha-2 code (e.g. "PE"); adds the country's English and
    /// local names to location matching.
    pub country_code: Option<String>,
    /// Region or state (e.g. "Cusco" or "California"), optional.
    pub region: Option<String>,
    /// Your level as a developer; jobs that ask for it rank higher.
    pub level: Level,
    /// Language to read: items clearly written in the other one are left out
    /// of the feeds (never out of what you saved).
    pub language: Language,
    /// IANA time zone (e.g. "America/Lima"), optional.
    pub timezone: Option<String>,
    /// Extra names that refer to the home city or country (e.g. "Perú").
    pub location_aliases: Vec<String>,
    pub preferred_modalities: Vec<Modality>,
    pub interests: Vec<Interest>,
    /// Terms that make an item less relevant (never hidden).
    pub avoid_keywords: Vec<String>,
}

/// Cities whose name is commonly written in more than one way.
const CITY_SPELLINGS: &[&[&str]] = &[&["cusco", "cuzco", "qosqo"]];

impl Profile {
    /// The home city, lowercased, with its other spellings.
    pub fn city_names(&self) -> Vec<String> {
        let Some(city) = self.home_city.as_deref().map(|c| c.trim().to_lowercase()) else {
            return Vec::new();
        };
        if city.is_empty() {
            return Vec::new();
        }
        CITY_SPELLINGS
            .iter()
            .find(|names| names.contains(&city.as_str()))
            .map_or_else(
                || vec![city],
                |names| names.iter().map(|n| (*n).to_owned()).collect(),
            )
    }

    /// All the names that identify the user's location, lowercased.
    pub fn location_terms(&self) -> Vec<String> {
        let from_code = self
            .country_code
            .as_deref()
            .map(crate::country::names)
            .unwrap_or_default();
        let mut terms: Vec<String> = Vec::new();
        for term in self
            .home_city
            .iter()
            .map(String::as_str)
            .chain(self.region.as_deref())
            .chain(self.country.as_deref())
            .chain(from_code)
            .chain(self.location_aliases.iter().map(String::as_str))
        {
            let term = term.trim().to_lowercase();
            if !term.is_empty() && !terms.contains(&term) {
                terms.push(term);
            }
        }
        terms
    }

    /// ISO alpha-2 code of the user's country: `country_code`, or the code of
    /// `country` written by name.
    pub fn home_code(&self) -> Option<&'static str> {
        self.country_code
            .as_deref()
            .and_then(crate::country::normalize_code)
            .or_else(|| {
                self.country
                    .as_deref()
                    .and_then(crate::country::code_for_name)
            })
    }

    /// Names of the user's country only (no city or region), lowercased.
    pub fn country_terms(&self) -> Vec<String> {
        let mut terms: Vec<String> = self
            .country
            .iter()
            .map(|c| c.trim().to_lowercase())
            .filter(|c| !c.is_empty())
            .collect();
        if let Some(code) = self.country_code.as_deref() {
            for name in crate::country::names(code) {
                let name = name.to_lowercase();
                if !terms.contains(&name) {
                    terms.push(name);
                }
            }
        }
        terms
    }
}

/// Whether `term` appears in `haystack` as a whole word or phrase.
///
/// Both inputs are expected lowercased. "ai" matches "ai hackathon" but not
/// "said".
pub fn contains_term(haystack: &str, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    haystack
        .match_indices(term)
        .any(|(start, _)| whole_term_at(haystack, start, start + term.len()))
}

/// Whether `haystack[start..end]` stands as a whole term (no letter or
/// digit right before or after it).
pub(crate) fn whole_term_at(haystack: &str, start: usize, end: usize) -> bool {
    let before_ok = haystack[..start]
        .chars()
        .next_back()
        .is_none_or(|c| !c.is_alphanumeric());
    let after_ok = haystack[end..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric());
    before_ok && after_ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_whole_words_only() {
        assert!(contains_term("ai hackathon in cusco", "ai"));
        assert!(contains_term("learn rust.", "rust"));
        assert!(contains_term(
            "machine learning bootcamp",
            "machine learning"
        ));
        assert!(!contains_term("he said hello", "ai"));
        assert!(!contains_term("trust", "rust"));
        assert!(!contains_term("anything", ""));
    }

    #[test]
    fn profile_deserializes_with_defaults() {
        let p: Profile = serde_json::from_str(r#"{"home_city":"Cusco"}"#).unwrap();
        assert_eq!(p.location_terms(), vec!["cusco"]);
        assert_eq!(p.interests, Vec::<Interest>::new());
    }

    #[test]
    fn country_code_adds_english_and_local_names() {
        let p = Profile {
            home_city: Some("Cusco".into()),
            region: Some("  ".into()),
            country_code: Some("pe".into()),
            ..Profile::default()
        };
        assert_eq!(p.location_terms(), ["cusco", "peru", "perú"]);
        assert_eq!(p.country_terms(), ["peru", "perú"]);
        let unknown = Profile {
            country_code: Some("ZZ".into()),
            ..Profile::default()
        };
        assert_eq!(unknown.location_terms(), Vec::<String>::new());
        assert_eq!(unknown.home_code(), None);
        assert_eq!(p.home_code(), Some("PE"));
        let by_name = Profile {
            country: Some("Perú".into()),
            ..Profile::default()
        };
        assert_eq!(by_name.home_code(), Some("PE"));
    }
}
