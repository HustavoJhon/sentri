//! Seniority: the user's level and the one a job asks for.

use serde::{Deserialize, Serialize};

use crate::{Category, Opportunity};

/// How experienced a developer is, from least to most.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Not stated: jobs of every level rank the same.
    #[default]
    Any,
    Trainee,
    Junior,
    Mid,
    Senior,
    Lead,
}

impl Level {
    /// Names accepted in `profile.level`, in order.
    pub const NAMES: &'static [&'static str] =
        &["any", "trainee", "junior", "mid", "senior", "lead"];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Trainee => "trainee",
            Self::Junior => "junior",
            Self::Mid => "mid",
            Self::Senior => "senior",
            Self::Lead => "lead",
        }
    }

    /// Steps between two levels.
    pub const fn distance(self, other: Self) -> u8 {
        (self as u8).abs_diff(other as u8)
    }

    fn of_word(word: &str) -> Option<Self> {
        Some(match word {
            "trainee" | "intern" | "internship" | "practicante" | "prácticas" | "practicas"
            | "pasante" | "pasantía" | "pasantia" | "becario" | "becaria" => Self::Trainee,
            "junior" | "júnior" | "jr" | "entry" | "graduate" | "grad" => Self::Junior,
            "semisenior" | "ssr" | "mid" | "middle" | "intermediate" | "intermedio" | "pleno" => {
                Self::Mid
            }
            "senior" | "sénior" | "sr" | "expert" | "experto" | "experta" => Self::Senior,
            "lead" | "leader" | "líder" | "lider" | "principal" | "staff" | "architect"
            | "arquitecto" | "arquitecta" | "manager" | "gerente" | "director" | "directora"
            | "executive" | "head" | "chief" | "cto" | "vp" => Self::Lead,
            _ => return None,
        })
    }

    /// Levels named in a short text such as a job title, without repeats.
    /// "Semi Senior" is mid-level, not senior.
    fn named(text: &str) -> Vec<Self> {
        let lower = text.to_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        let mut out = Vec::new();
        let mut i = 0;
        while i < words.len() {
            let semi = matches!(words[i], "semi" | "mid")
                && matches!(words.get(i + 1), Some(&("senior" | "sénior" | "sr")));
            let level = if semi {
                i += 1;
                Some(Self::Mid)
            } else {
                Self::of_word(words[i])
            };
            if let Some(level) = level
                && !out.contains(&level)
            {
                out.push(level);
            }
            i += 1;
        }
        out
    }

    /// Levels a job is open to: the ones its title names or, when it names
    /// none, the ones the platform published as tags. Empty when unknown.
    pub fn asked_by(o: &Opportunity) -> Vec<Self> {
        let titled = Self::named(&o.title);
        if !titled.is_empty() {
            return titled;
        }
        let mut out: Vec<Self> = Vec::new();
        for tag in &o.tags {
            let level = match tag.as_str() {
                "entry-level" => Self::Junior,
                "mid-level" | "semi-senior" => Self::Mid,
                // Other tags name fields ("product manager"), not levels.
                "junior" | "senior" | "expert" | "manager" | "director" | "executive" => {
                    match Self::of_word(tag) {
                        Some(level) => level,
                        None => continue,
                    }
                }
                _ => continue,
            };
            if !out.contains(&level) {
                out.push(level);
            }
        }
        if out.is_empty() && o.category == Category::Internship {
            out.push(Self::Trainee);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CanonicalUrl, SourceKind};

    fn job(title: &str, tags: &[&str]) -> Opportunity {
        let url = CanonicalUrl::parse("https://jobs.example/1").unwrap();
        let mut o = Opportunity::new(
            SourceKind::Himalayas,
            "jobs",
            "https://jobs.example/1",
            &url,
            title,
            chrono::Utc::now(),
        );
        o.category = Category::Job;
        o.tags = tags.iter().map(|t| (*t).to_owned()).collect();
        o
    }

    #[test]
    fn reads_levels_from_titles_in_both_languages() {
        for (title, expected) in [
            ("Senior Rust Engineer", vec![Level::Senior]),
            ("Desarrollador Net Jr - 100% remoto", vec![Level::Junior]),
            (
                "Backend Developer (Junior / Semi Senior)",
                vec![Level::Junior, Level::Mid],
            ),
            ("Desarrollador Semi-Senior", vec![Level::Mid]),
            ("Technical Lead IA", vec![Level::Lead]),
            ("Practicante de sistemas", vec![Level::Trainee]),
            ("Full-Stack Developer", vec![]),
            ("Internal Tools Developer", vec![]),
        ] {
            assert_eq!(Level::asked_by(&job(title, &[])), expected, "{title}");
        }
    }

    #[test]
    fn tags_only_count_when_the_title_is_silent() {
        let tags = ["himalayas", "entry-level", "mid-level", "product manager"];
        assert_eq!(
            Level::asked_by(&job("Web Developer", &tags)),
            [Level::Junior, Level::Mid]
        );
        assert_eq!(
            Level::asked_by(&job("Senior Software Engineer, Platform", &tags)),
            [Level::Senior],
            "a wrong tag does not hide what the title says"
        );
        let mut intern = job("Application Developer", &[]);
        intern.category = Category::Internship;
        assert_eq!(Level::asked_by(&intern), [Level::Trainee]);
    }

    #[test]
    fn names_match_the_configuration_format() {
        for name in Level::NAMES {
            let level: Level = serde_json::from_str(&format!("\"{name}\"")).unwrap();
            assert_eq!(level.as_str(), *name);
        }
        assert_eq!(Level::Junior.distance(Level::Senior), 2);
    }
}
