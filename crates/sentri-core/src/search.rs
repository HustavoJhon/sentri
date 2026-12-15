//! Search text: what the user typed, parsed into terms.
//!
//! Syntax (case-insensitive, every term must match):
//!
//! - `rust remote` — words, matched as prefixes (`rus` finds Rust) in any field;
//! - `"machine learning"` — an exact phrase;
//! - `field:value` or `field:"two words"` — only in one field. Fields:
//!   `title`, `desc`, `org` (company, organization, author), `place`
//!   (city, country, where candidates may work from), `tag`, `tech`/`lang`
//!   (title, description and tags), `category` and `source`.
//!
//! [`Search::fts5`] turns the terms into an SQLite FTS5 `MATCH` expression in
//! which every value is quoted: nothing the user types becomes an operator.

use serde::{Deserialize, Serialize};

/// Where a term must appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchField {
    Title,
    Description,
    Organization,
    Place,
    Tag,
    /// Technology or programming language: title, description or tags.
    Tech,
    Category,
    Source,
}

impl SearchField {
    pub const ALL: [Self; 8] = [
        Self::Title,
        Self::Description,
        Self::Organization,
        Self::Place,
        Self::Tag,
        Self::Tech,
        Self::Category,
        Self::Source,
    ];

    /// Name used in the search syntax.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "desc",
            Self::Organization => "org",
            Self::Place => "place",
            Self::Tag => "tag",
            Self::Tech => "tech",
            Self::Category => "category",
            Self::Source => "source",
        }
    }

    /// Accepts the name and its common synonyms (English and Spanish).
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name.to_lowercase().as_str() {
            "title" | "titulo" | "título" => Self::Title,
            "desc" | "description" | "descripcion" | "descripción" => Self::Description,
            "org" | "company" | "organization" | "organisation" | "empresa" | "organizacion"
            | "organización" | "by" => Self::Organization,
            "place" | "city" | "country" | "location" | "where" | "lugar" | "ciudad" | "pais"
            | "país" => Self::Place,
            "tag" | "tags" | "etiqueta" => Self::Tag,
            "tech" | "lang" | "language" | "tecnologia" | "tecnología" | "lenguaje" => Self::Tech,
            "category" | "cat" | "type" | "categoria" | "categoría" => Self::Category,
            "source" | "from" | "fuente" => Self::Source,
            _ => return None,
        })
    }

    /// Columns of the `opportunity_search` index (migration 0008).
    const fn columns(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "body",
            Self::Organization => "org",
            Self::Place => "place",
            Self::Tag => "tags",
            Self::Tech => "{title body tags}",
            Self::Category => "category",
            Self::Source => "source",
        }
    }
}

/// One thing that must match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub field: Option<SearchField>,
    pub text: String,
    /// Quoted by the user: matched as typed, not as a prefix.
    pub exact: bool,
}

/// Parsed search text.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Search {
    pub terms: Vec<Term>,
}

impl Search {
    pub fn parse(input: &str) -> Self {
        let mut terms = Vec::new();
        let mut chars = input.chars().peekable();
        loop {
            while chars.next_if(|c| c.is_whitespace()).is_some() {}
            let Some(&first) = chars.peek() else { break };
            let mut word = String::new();
            let mut field = None;
            let mut exact = false;
            if first == '"' {
                chars.next();
                word = chars.by_ref().take_while(|&c| c != '"').collect();
                exact = true;
            } else {
                while let Some(c) = chars.next_if(|c| !c.is_whitespace()) {
                    if c == ':'
                        && field.is_none()
                        && let Some(f) = SearchField::parse(&word)
                    {
                        field = Some(f);
                        word.clear();
                        if chars.next_if_eq(&'"').is_some() {
                            word = chars.by_ref().take_while(|&c| c != '"').collect();
                            exact = true;
                            break;
                        }
                        continue;
                    }
                    word.push(c);
                }
            }
            let text = word.split_whitespace().collect::<Vec<_>>().join(" ");
            // Nothing searchable (punctuation only): FTS5 would reject it.
            if text.chars().any(char::is_alphanumeric) {
                terms.push(Term { field, text, exact });
            }
        }
        Self { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// FTS5 `MATCH` expression, or `None` when there is nothing to search.
    pub fn fts5(&self) -> Option<String> {
        if self.terms.is_empty() {
            return None;
        }
        let parts: Vec<String> = self
            .terms
            .iter()
            .map(|term| {
                let quoted = format!("\"{}\"", term.text.replace('"', "\"\""));
                // A one-letter prefix matches nearly everything and has no
                // prefix index: single characters match whole words only.
                let prefix = !term.exact && term.text.chars().count() >= 2;
                let phrase = if prefix { quoted + "*" } else { quoted };
                match term.field {
                    Some(field) => format!("{} : {phrase}", field.columns()),
                    None => phrase,
                }
            })
            .collect();
        Some(parts.join(" AND "))
    }

    /// FTS5 expression matching any of `values` as whole words (or exact
    /// phrases) in `field`: the technology filter, where `go` must not
    /// find "Google". Every value is quoted; `None` when there is nothing
    /// to match.
    pub fn any_of(field: SearchField, values: &[String]) -> Option<String> {
        let alternatives: Vec<String> = values
            .iter()
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
            .map(|v| format!("{} : \"{}\"", field.columns(), v.replace('"', "\"\"")))
            .collect();
        (!alternatives.is_empty()).then(|| format!("({})", alternatives.join(" OR ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn term(field: Option<SearchField>, text: &str, exact: bool) -> Term {
        Term {
            field,
            text: text.into(),
            exact,
        }
    }

    #[test]
    fn any_of_quotes_each_value_as_a_whole_word() {
        assert_eq!(
            Search::any_of(
                SearchField::Tech,
                &["Rust".into(), " ".into(), "C\"#".into()]
            ),
            Some("({title body tags} : \"Rust\" OR {title body tags} : \"C\"\"#\")".into())
        );
        assert_eq!(Search::any_of(SearchField::Tech, &[]), None);
    }

    #[test]
    fn parses_words_phrases_and_fields() {
        let s = Search::parse(r#"  rust "machine learning" org:Acme place:"San Isidro" lang:c++ "#);
        assert_eq!(
            s.terms,
            vec![
                term(None, "rust", false),
                term(None, "machine learning", true),
                term(Some(SearchField::Organization), "Acme", false),
                term(Some(SearchField::Place), "San Isidro", true),
                term(Some(SearchField::Tech), "c++", false),
            ]
        );
    }

    #[test]
    fn unknown_fields_and_urls_are_plain_words() {
        let s = Search::parse("foo:bar https://x.dev");
        assert_eq!(
            s.terms,
            vec![
                term(None, "foo:bar", false),
                term(None, "https://x.dev", false)
            ]
        );
        assert_eq!(
            SearchField::parse("Empresa"),
            Some(SearchField::Organization)
        );
        for field in SearchField::ALL {
            assert_eq!(SearchField::parse(field.name()), Some(field));
        }
    }

    #[test]
    fn drops_terms_without_letters_or_digits() {
        assert!(Search::parse(r#" - !!! "" tag: "#).is_empty());
        assert_eq!(Search::parse("").fts5(), None);
    }

    #[test]
    fn builds_a_quoted_match_expression() {
        let s = Search::parse(r#"rust c "a""b" title:"open source" x"#);
        assert_eq!(
            s.fts5().unwrap(),
            r#""rust"* AND "c" AND "a" AND "b" AND title : "open source" AND "x""#
        );
        // Quotes and FTS operators inside a value stay literal.
        let tricky = Search::parse(r#"NEAR(a b) OR* tag:x"y"#);
        assert_eq!(
            tricky.fts5().unwrap(),
            r#""NEAR(a"* AND "b)"* AND "OR*"* AND tags : "x""y"*"#
        );
        assert_eq!(
            Search::parse("tech:rust").fts5().unwrap(),
            r#"{title body tags} : "rust"*"#
        );
    }
}
