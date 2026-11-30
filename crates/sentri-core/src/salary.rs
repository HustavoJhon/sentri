//! Published salaries, normalized without guessing.
//!
//! Sources write pay as free text (`$57K - $67K`, `USD 1500–2200 / month`,
//! `S/ 3000 mensual`). [`Salary::parse`] keeps only what the text states:
//! the amounts, an ISO 4217 currency when the code or an unambiguous symbol
//! is present, and the period when it is written. A bare `$` is shared by
//! many currencies, so it only becomes a code when the caller knows the
//! source's convention (`default_currency`). Amounts are never converted.

use std::fmt;

use serde::{Deserialize, Serialize};

/// How often the amount is paid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SalaryPeriod {
    Hour,
    Day,
    Week,
    Month,
    Year,
}

impl SalaryPeriod {
    pub const ALL: [Self; 5] = [Self::Hour, Self::Day, Self::Week, Self::Month, Self::Year];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hour => "hour",
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
            Self::Year => "year",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

/// A pay range as published. `None` fields were not stated.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Salary {
    pub min: Option<u64>,
    pub max: Option<u64>,
    /// ISO 4217 code (`USD`, `PEN`, `EUR`).
    pub currency: Option<String>,
    pub period: Option<SalaryPeriod>,
}

/// ISO 4217 codes recognized in text.
const CODES: &[&str] = &[
    "USD", "EUR", "GBP", "PEN", "CAD", "AUD", "NZD", "MXN", "BRL", "CLP", "COP", "ARS", "UYU",
    "BOB", "PYG", "CRC", "GTQ", "DOP", "INR", "JPY", "CNY", "KRW", "SGD", "HKD", "CHF", "SEK",
    "NOK", "DKK", "PLN", "CZK", "HUF", "RON", "TRY", "ILS", "AED", "SAR", "ZAR", "NGN", "KES",
    "EGP", "PHP", "IDR", "MYR", "THB", "VND", "PKR", "BDT", "UAH",
];

/// Symbols that name exactly one currency, longest first.
const SYMBOLS: &[(&str, &str)] = &[
    ("us$", "USD"),
    ("usd$", "USD"),
    ("ca$", "CAD"),
    ("c$", "CAD"),
    ("a$", "AUD"),
    ("au$", "AUD"),
    ("nz$", "NZD"),
    ("r$", "BRL"),
    ("mx$", "MXN"),
    ("s/.", "PEN"),
    ("s/", "PEN"),
    ("€", "EUR"),
    ("£", "GBP"),
    ("₹", "INR"),
    ("₩", "KRW"),
    ("₱", "PHP"),
    ("₺", "TRY"),
    ("₪", "ILS"),
    ("zł", "PLN"),
];

const PERIODS: &[(&str, SalaryPeriod)] = &[
    ("per hour", SalaryPeriod::Hour),
    ("an hour", SalaryPeriod::Hour),
    ("hourly", SalaryPeriod::Hour),
    ("/hour", SalaryPeriod::Hour),
    ("/hr", SalaryPeriod::Hour),
    ("/h", SalaryPeriod::Hour),
    ("por hora", SalaryPeriod::Hour),
    ("per day", SalaryPeriod::Day),
    ("daily", SalaryPeriod::Day),
    ("/day", SalaryPeriod::Day),
    ("por día", SalaryPeriod::Day),
    ("per week", SalaryPeriod::Week),
    ("weekly", SalaryPeriod::Week),
    ("/week", SalaryPeriod::Week),
    ("/wk", SalaryPeriod::Week),
    ("per month", SalaryPeriod::Month),
    ("monthly", SalaryPeriod::Month),
    ("/month", SalaryPeriod::Month),
    ("/mo", SalaryPeriod::Month),
    ("/mes", SalaryPeriod::Month),
    ("mensual", SalaryPeriod::Month),
    ("al mes", SalaryPeriod::Month),
    ("per year", SalaryPeriod::Year),
    ("per annum", SalaryPeriod::Year),
    ("yearly", SalaryPeriod::Year),
    ("annual", SalaryPeriod::Year),
    ("annually", SalaryPeriod::Year),
    ("/year", SalaryPeriod::Year),
    ("/yr", SalaryPeriod::Year),
    ("/y", SalaryPeriod::Year),
    ("p.a.", SalaryPeriod::Year),
    ("anual", SalaryPeriod::Year),
    ("al año", SalaryPeriod::Year),
];

/// Normalizes a currency code or an unambiguous symbol to ISO 4217.
pub fn currency_code(text: &str) -> Option<&'static str> {
    let t = text.trim();
    CODES
        .iter()
        .copied()
        .find(|c| c.eq_ignore_ascii_case(t))
        .or_else(|| {
            let lower = t.to_lowercase();
            SYMBOLS.iter().find(|(s, _)| *s == lower).map(|(_, c)| *c)
        })
}

fn find_currency(lower: &str) -> Option<&'static str> {
    let words = lower.split(|c: char| !c.is_ascii_alphabetic());
    for word in words {
        if word.len() == 3
            && let Some(code) = CODES.iter().find(|c| c.eq_ignore_ascii_case(word))
        {
            return Some(code);
        }
    }
    SYMBOLS
        .iter()
        .find(|(symbol, _)| lower.contains(symbol))
        .map(|(_, code)| *code)
}

fn find_period(lower: &str) -> Option<SalaryPeriod> {
    let compact: String = lower.split_whitespace().collect::<Vec<_>>().join(" ");
    let squeezed = compact.replace(" /", "/").replace("/ ", "/");
    PERIODS.iter().find_map(|(term, period)| {
        let hit = squeezed.match_indices(term).any(|(i, _)| {
            let after = squeezed[i + term.len()..].chars().next();
            // "/h" must not match "/hour"'s prefix of another word, e.g. "/home".
            after.is_none_or(|c| !c.is_alphabetic())
        });
        hit.then_some(*period)
    })
}

/// Amounts in the text: `57K`, `1,500`, `1.500`, `14.50`, `2 200`.
fn amounts(text: &str) -> Vec<u64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut digits = String::new();
        let mut decimals = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                digits.push(c);
                i += 1;
            } else if matches!(c, ',' | '.' | ' ' | '\u{a0}')
                && chars
                    .get(i + 1..i + 4)
                    .is_some_and(|g| g.iter().all(char::is_ascii_digit))
                && chars.get(i + 4).is_none_or(|n| !n.is_ascii_digit())
            {
                // Thousands separator: exactly three digits follow.
                i += 1;
            } else if matches!(c, '.' | ',') && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
                i += 1;
                while i < chars.len() && chars[i].is_ascii_digit() {
                    decimals.push(chars[i]);
                    i += 1;
                }
                break;
            } else {
                break;
            }
        }
        let Ok(whole) = digits.parse::<u64>() else {
            continue;
        };
        let thousands = chars.get(i).is_some_and(|c| matches!(c, 'k' | 'K'))
            && chars.get(i + 1).is_none_or(|c| !c.is_alphabetic());
        let value = if thousands {
            let fraction: u64 = format!("{decimals:0<3}")
                .get(..3)
                .and_then(|d| d.parse().ok())
                .unwrap_or(0);
            whole.saturating_mul(1_000).saturating_add(fraction)
        } else {
            whole
        };
        out.push(value);
    }
    out
}

impl Salary {
    /// Reads a published salary. Returns `None` when the text has no amount.
    pub fn parse(text: &str, default_currency: Option<&str>) -> Option<Self> {
        let lower = text.to_lowercase();
        let values = amounts(text);
        let (min, max) = match values.as_slice() {
            [] => return None,
            [only] => (Some(*only), None),
            [a, b, ..] => (Some(*a.min(b)), Some(*a.max(b))),
        };
        let max = max.filter(|m| Some(*m) != min);
        let currency = find_currency(&lower)
            .or_else(|| {
                lower
                    .contains('$')
                    .then(|| default_currency.and_then(currency_code))
                    .flatten()
            })
            .map(str::to_owned);
        Some(Self {
            min,
            max,
            currency,
            period: find_period(&lower),
        })
    }

    /// `USD 57,000–67,000 / year`, `PEN 3,000 / month`, `$14 / hour`.
    pub fn label(&self) -> Option<String> {
        let amount = match (self.min, self.max) {
            (Some(min), Some(max)) => format!("{}–{}", group(min), group(max)),
            (Some(v), None) | (None, Some(v)) => group(v),
            (None, None) => return None,
        };
        let mut out = match &self.currency {
            Some(code) => format!("{code} {amount}"),
            None => amount,
        };
        if let Some(period) = self.period {
            out.push_str(" / ");
            out.push_str(period.as_str());
        }
        Some(out)
    }
}

impl fmt::Display for Salary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label().unwrap_or_default())
    }
}

fn group(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Salary {
        Salary::parse(text, None).unwrap()
    }

    #[test]
    fn reads_ranges_with_thousands_suffixes() {
        let s = Salary::parse("$57K - $67K", Some("USD")).unwrap();
        assert_eq!((s.min, s.max), (Some(57_000), Some(67_000)));
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(s.period, None, "the period is not written");
        assert_eq!(s.label().unwrap(), "USD 57,000–67,000");

        let s = parse("$170k - $200k");
        assert_eq!(s.currency, None, "a bare $ is ambiguous without a default");
        assert_eq!((s.min, s.max), (Some(170_000), Some(200_000)));

        assert_eq!(parse("€42.5k").min, Some(42_500));
    }

    #[test]
    fn normalizes_currencies_and_periods() {
        let s = Salary::parse("$14/hour", Some("USD")).unwrap();
        assert_eq!(s.min, Some(14));
        assert_eq!(s.period, Some(SalaryPeriod::Hour));
        assert_eq!(s.label().unwrap(), "USD 14 / hour");

        let s = parse("USD 1500–2200 / month");
        assert_eq!(s.currency.as_deref(), Some("USD"));
        assert_eq!(s.period, Some(SalaryPeriod::Month));
        assert_eq!((s.min, s.max), (Some(1_500), Some(2_200)));

        let s = parse("S/ 3,000 mensual");
        assert_eq!(s.currency.as_deref(), Some("PEN"));
        assert_eq!(s.min, Some(3_000));
        assert_eq!(s.period, Some(SalaryPeriod::Month));

        assert_eq!(parse("£40,000 per annum").currency.as_deref(), Some("GBP"));
        assert_eq!(parse("€ 4.000 /mes").min, Some(4_000));
        assert_eq!(parse("R$ 8.000").currency.as_deref(), Some("BRL"));
        assert_eq!(parse("CA$90,000 yearly").period, Some(SalaryPeriod::Year));
        assert_eq!(parse("90000 eur").currency.as_deref(), Some("EUR"));
        assert_eq!(currency_code("s/"), Some("PEN"));
        assert_eq!(currency_code("usd"), Some("USD"));
        assert_eq!(currency_code("$"), None);
    }

    #[test]
    fn keeps_unknowns_unknown() {
        assert_eq!(Salary::parse("", Some("USD")), None);
        assert_eq!(Salary::parse("Competitive", Some("USD")), None);
        let s = parse("2000");
        assert_eq!((s.currency, s.period), (None, None));
        assert_eq!(parse("4000 - 4000 USD").max, None, "equal bounds collapse");
        assert_eq!(parse("90k - 70k").min, Some(70_000), "bounds are ordered");
        assert_eq!(parse("1,500/home office").period, None);
        assert_eq!(Salary::default().label(), None);
    }

    #[test]
    fn periods_round_trip() {
        for p in SalaryPeriod::ALL {
            assert_eq!(SalaryPeriod::from_db(p.as_str()), Some(p));
        }
    }
}
