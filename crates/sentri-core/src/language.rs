//! Language of an item, read from its own text, and the one the user wants.
//!
//! Sources rarely declare a language, so it is told from common words and
//! spelling. Only Spanish and English are recognized; when the text gives no
//! clear answer the item counts as unknown and is never hidden.

use serde::{Deserialize, Serialize};

use crate::Opportunity;

/// A language to read, or any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// Not restricted.
    #[default]
    Any,
    Spanish,
    English,
}

/// Words that are common in Spanish and are not English words.
const SPANISH: &[&str] = &[
    "al", "aprende", "aprender", "así", "cómo", "como", "con", "crea", "cuando", "curso", "cursos",
    "de", "del", "desde", "donde", "el", "ella", "en", "entre", "es", "esta", "estas", "este",
    "esto", "estos", "fue", "gratis", "hasta", "hay", "la", "las", "lo", "los", "más", "mejor",
    "mejores", "mi", "muy", "nos", "nueva", "nuevas", "nuevo", "nuevos", "para", "pero", "por",
    "porque", "que", "quien", "se", "ser", "si", "sin", "sobre", "son", "su", "sus", "también",
    "tras", "tu", "tus", "un", "una", "unas", "unos", "y", "ya",
];

/// Words that are common in English and are not Spanish words.
const ENGLISH: &[&str] = &[
    "about", "after", "all", "an", "and", "are", "as", "at", "be", "best", "better", "build",
    "but", "by", "can", "first", "for", "from", "has", "have", "how", "in", "into", "is", "it",
    "its", "more", "new", "not", "now", "of", "off", "on", "our", "out", "over", "says", "that",
    "the", "their", "these", "this", "to", "up", "using", "was", "we", "what", "when", "which",
    "who", "why", "will", "with", "you", "your",
];

/// Characters of the description that are read: enough to be sure, and
/// cheap when every stored item is checked.
const SUMMARY_CHARS: usize = 400;

impl Language {
    /// Names accepted in `profile.language`, in order.
    pub const NAMES: &'static [&'static str] = &["any", "spanish", "english"];

    pub const ALL: [Self; 3] = [Self::Any, Self::Spanish, Self::English];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Spanish => "spanish",
            Self::English => "english",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any language",
            Self::Spanish => "Spanish",
            Self::English => "English",
        }
    }

    /// The language a text is written in, or `None` when it is not clear
    /// (a name, a version number, another language).
    pub fn detect(title: &str, summary: Option<&str>) -> Option<Self> {
        let mut score = Score::default();
        // The title is what the list shows, so it weighs more.
        score.read(title, 2);
        if let Some(summary) = summary {
            let end = summary
                .char_indices()
                .nth(SUMMARY_CHARS)
                .map_or(summary.len(), |(i, _)| i);
            score.read(&summary[..end], 1);
        }
        match score.spanish.cmp(&score.english) {
            std::cmp::Ordering::Greater => Some(Self::Spanish),
            std::cmp::Ordering::Less => Some(Self::English),
            std::cmp::Ordering::Equal => None,
        }
    }

    /// Whether an item can be shown to someone who reads this language.
    /// Items whose language is unknown always can.
    pub fn accepts(self, title: &str, summary: Option<&str>) -> bool {
        self == Self::Any || Self::detect(title, summary).is_none_or(|found| found == self)
    }

    /// [`Language::accepts`] for a whole item.
    pub fn accepts_item(self, o: &Opportunity) -> bool {
        self.accepts(&o.title, o.summary.as_deref())
    }
}

#[derive(Debug, Default)]
struct Score {
    spanish: u32,
    english: u32,
}

impl Score {
    fn read(&mut self, text: &str, weight: u32) {
        // The possessive: "Nvidia's lawsuit".
        if ["'s ", "\u{2019}s "].iter().any(|s| text.contains(s)) {
            self.english += weight;
        }
        for word in text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
        {
            // Acronyms are the same in both ("IT", "ES").
            if word.len() > 1 && word.chars().all(char::is_uppercase) {
                continue;
            }
            let word = word.to_lowercase();
            if SPANISH.contains(&word.as_str()) || looks_spanish(&word) {
                self.spanish += weight;
            } else if ENGLISH.contains(&word.as_str()) || looks_english(&word) {
                self.english += weight;
            }
        }
    }
}

/// Spelling that Spanish has and English does not.
fn looks_spanish(word: &str) -> bool {
    word.contains(['ñ', 'á', 'é', 'í', 'ó', 'ú'])
        || (word.len() > 6
            && ["ciones", "mente", "idad", "idades", "ando", "iendo"]
                .iter()
                .any(|end| word.ends_with(end)))
}

/// Endings that English has and Spanish does not.
fn looks_english(word: &str) -> bool {
    word.len() > 5
        && ["ing", "tion", "tions", "ed", "ly", "ness", "ity", "ies"]
            .iter()
            .any(|end| word.ends_with(end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_spanish_from_english() {
        for title in [
            "Todos los cursos de Platzi gratis hasta el domingo",
            "Hackatón Cusco 2026",
            "Desarrollador Backend con Python",
            "Google presenta su nuevo modelo",
        ] {
            assert_eq!(
                Language::detect(title, None),
                Some(Language::Spanish),
                "{title}"
            );
        }
        for title in [
            "How we made our compiler faster",
            "Announcing rustup 1.29.2",
            "The future of AI in Peru",
            "OpenAI is testing a new model",
            "Nvidia\u{2019}s secret lawsuit",
        ] {
            assert_eq!(
                Language::detect(title, None),
                Some(Language::English),
                "{title}"
            );
        }
    }

    #[test]
    fn unclear_text_is_unknown_and_never_hidden() {
        for title in ["GDG Cusco", "Rust 1.99", "Full-Stack Developer", ""] {
            assert_eq!(Language::detect(title, None), None, "{title}");
            assert!(Language::Spanish.accepts(title, None));
            assert!(Language::English.accepts(title, None));
        }
    }

    #[test]
    fn the_description_decides_when_the_title_is_silent() {
        let found = Language::detect(
            "Full-Stack Developer",
            Some("Buscamos una persona con experiencia en React para el equipo"),
        );
        assert_eq!(found, Some(Language::Spanish));
        assert!(!Language::English.accepts("DevFest", Some("Únete a la comunidad")));
        assert!(Language::Any.accepts("DevFest", Some("Únete a la comunidad")));
    }

    #[test]
    fn names_match_the_configuration_format() {
        for (name, language) in Language::NAMES.iter().zip(Language::ALL) {
            let read: Language = serde_json::from_str(&format!("\"{name}\"")).unwrap();
            assert_eq!((read, read.as_str()), (language, *name));
        }
    }
}
