//! Marks the words a search matched, the way the search matches them:
//! at the start of a word, ignoring case and accents ("peru" marks "Perú").

use ratatui::style::Style;
use ratatui::text::Span;
use sentri_core::{FeedQuery, SearchField};

/// Terms to mark for a query: plain words, title and technology terms, and
/// the technology filter. Other fields (org, place…) are not in titles.
pub fn terms(q: &FeedQuery) -> Vec<String> {
    let search = q.search();
    let mut out: Vec<String> = search
        .terms
        .iter()
        .filter(|t| matches!(t.field, None | Some(SearchField::Title | SearchField::Tech)))
        .map(|t| t.text.clone())
        .chain(q.technologies.iter().cloned())
        .map(|t| fold(t.trim()))
        .filter(|t| !t.is_empty())
        .collect();
    // Longest first, so "rust" does not cut "rustacean" short.
    out.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));
    out.dedup();
    out
}

/// `text` split into spans, with every matched term in `mark`.
pub fn spans<'a>(text: &'a str, terms: &[String], base: Style, mark: Style) -> Vec<Span<'a>> {
    if terms.is_empty() {
        return vec![Span::styled(text, base)];
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = Vec::new();
    let mut plain_from = 0;
    let mut i = 0;
    while i < chars.len() {
        let at_word_start = i == 0 || !chars[i - 1].1.is_alphanumeric();
        let matched = at_word_start
            .then(|| terms.iter().find_map(|t| match_len(&chars[i..], t)))
            .flatten();
        if let Some(len) = matched {
            let start = chars[i].0;
            let end = chars.get(i + len).map_or(text.len(), |c| c.0);
            if plain_from < start {
                out.push(Span::styled(&text[plain_from..start], base));
            }
            out.push(Span::styled(&text[start..end], mark));
            plain_from = end;
            i += len;
        } else {
            i += 1;
        }
    }
    if plain_from < text.len() {
        out.push(Span::styled(&text[plain_from..], base));
    }
    out
}

/// Characters of `text` a folded `term` covers from its start, if any.
fn match_len(text: &[(usize, char)], term: &str) -> Option<usize> {
    let mut n = 0;
    for want in term.chars() {
        let (_, have) = text.get(n)?;
        if fold_char(*have) != want {
            return None;
        }
        n += 1;
    }
    (n > 0).then_some(n)
}

fn fold(text: &str) -> String {
    text.chars().map(fold_char).collect()
}

/// Lowercase without accents, one character for one character.
fn fold_char(c: char) -> char {
    let lower = c.to_lowercase().next().unwrap_or(c);
    match lower {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;

    fn marked(text: &str, query: &str) -> Vec<String> {
        let q = FeedQuery {
            text: Some(query.into()),
            ..FeedQuery::default()
        };
        let mark = Style::new().add_modifier(Modifier::UNDERLINED);
        spans(text, &terms(&q), Style::new(), mark)
            .into_iter()
            .filter(|s| s.style == mark)
            .map(|s| s.content.into_owned())
            .collect()
    }

    #[test]
    fn marks_word_prefixes_ignoring_case_and_accents() {
        assert_eq!(marked("Rust meetup in Perú", "rust PERU"), ["Rust", "Perú"]);
        assert_eq!(
            marked("Trusted Rustacean", "rust"),
            ["Rust"],
            "word starts only"
        );
        assert_eq!(marked("Hackathon IA", "hack"), ["Hack"]);
        assert_eq!(
            marked("Machine learning day", "\"machine learning\""),
            ["Machine learning"]
        );
        assert_eq!(
            marked("Rust", "org:rust"),
            Vec::<String>::new(),
            "other fields"
        );
        assert_eq!(marked("日本語 Rust", "rust"), ["Rust"]);
    }

    #[test]
    fn the_technology_filter_is_marked_too_and_nothing_is_lost() {
        let q = FeedQuery {
            technologies: vec!["Go".into()],
            ..FeedQuery::default()
        };
        let text = "Go and Google";
        let out = spans(text, &terms(&q), Style::new(), Style::new().italic());
        assert_eq!(
            out.iter().map(|s| s.content.as_ref()).collect::<String>(),
            text
        );
        assert_eq!(out[0].content, "Go");
        assert_eq!(spans("x", &[], Style::new(), Style::new()).len(), 1);
    }
}
