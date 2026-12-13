//! Splits a GitHub list search into the qualifiers a list understands
//! (`owner:rust-lang`, `label:"good first issue"`, `is:following`,
//! `updated:7d`…) and the rest, which goes to the feed's [`Search`]
//! syntax (words, phrases, `tech:`, `desc:`…).
//!
//! [`Search`]: crate::search::Search

/// A qualifier and its value, unquoted and lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Qualifier {
    pub key: String,
    pub value: String,
}

/// Words, keeping `"quoted phrases"` (and `key:"quoted value"`) whole.
fn tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for c in input.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                current.push(c);
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Takes the qualifiers whose key is in `known`; returns them and the
/// remaining text.
pub fn split(input: &str, known: &[&str]) -> (Vec<Qualifier>, String) {
    let mut found = Vec::new();
    let mut rest = Vec::new();
    for token in tokens(input) {
        let parsed = token.split_once(':').and_then(|(k, v)| {
            let key = k.to_ascii_lowercase();
            let value = v.trim_matches('"').trim().to_lowercase();
            (known.contains(&key.as_str()) && !value.is_empty()).then_some(Qualifier { key, value })
        });
        match parsed {
            Some(q) => found.push(q),
            None => rest.push(token),
        }
    }
    (found, rest.join(" "))
}

/// `7d`, `2w`, `3m` (months of 30 days) or a bare number of days.
pub fn days(value: &str) -> Option<i64> {
    let value = value.trim().trim_start_matches(['<', '=']);
    let (number, unit) = match value.char_indices().last()? {
        (i, 'd') => (&value[..i], 1),
        (i, 'w') => (&value[..i], 7),
        (i, 'm') => (&value[..i], 30),
        _ => (value, 1),
    };
    let n: i64 = number.parse().ok()?;
    (n > 0).then_some(n * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_values_stay_whole_and_unknown_keys_stay_text() {
        let (q, rest) = split(
            r#"label:"Good First Issue" owner:Tokio-rs async "exact phrase" tech:rust"#,
            &["label", "owner"],
        );
        assert_eq!(
            q,
            [
                Qualifier {
                    key: "label".into(),
                    value: "good first issue".into()
                },
                Qualifier {
                    key: "owner".into(),
                    value: "tokio-rs".into()
                },
            ]
        );
        assert_eq!(rest, r#"async "exact phrase" tech:rust"#);
        assert_eq!(split("is:", &["is"]).1, "is:", "empty values are text");
    }

    #[test]
    fn day_windows() {
        assert_eq!(days("7d"), Some(7));
        assert_eq!(days("<2w"), Some(14));
        assert_eq!(days("3m"), Some(90));
        assert_eq!(days("10"), Some(10));
        assert_eq!(days("0d"), None);
        assert_eq!(days("soon"), None);
    }
}
