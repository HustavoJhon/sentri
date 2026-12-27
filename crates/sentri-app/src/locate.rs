//! Where this computer is, as a suggestion the user confirms.
//!
//! Nothing here is exact, so nothing is saved without asking:
//!
//! - the **GitHub profile** location is written by its owner: the best clue;
//! - the **network** estimate comes from the public IP address. It is often
//!   the city of the Internet provider, not yours (connections all over Peru
//!   appear in Lima);
//! - the **system time zone** only tells the country, without any request.
//!
//! The network lookup runs only when asked for (`sentri locate`, Ctrl-L in
//! the setup wizard). It sends no data, but the service sees the IP address,
//! like any site. The address is neither read nor stored.

use sentri_core::country;
use serde_json::Value;
use url::Url;

use crate::{Sentri, timezone};

/// Free service without a key; answers for the calling address.
const ENDPOINT: &str = "https://get.geojs.io/v1/ip/geo.json";

/// A place, as far as it is known.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Place {
    pub city: Option<String>,
    pub region: Option<String>,
    /// ISO alpha-2.
    pub country: Option<&'static str>,
    pub timezone: Option<String>,
}

impl Place {
    /// `Cusco, Peru`.
    pub fn label(&self) -> String {
        let country = self.country.and_then(country::name).map(str::to_owned);
        let parts: Vec<String> = [self.city.clone(), country].into_iter().flatten().collect();
        if parts.is_empty() {
            "unknown".into()
        } else {
            parts.join(", ")
        }
    }
}

/// What the suggested city is based on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Basis {
    GitHub,
    Network,
    TimeZone,
    Nothing,
}

/// Every clue found, kept apart so the user can judge them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Clues {
    pub github: Option<Place>,
    pub network: Option<Place>,
    /// Why the network estimate is missing.
    pub network_error: Option<String>,
    /// Country and zone of the system clock.
    pub system: Place,
}

impl Clues {
    /// The best guess: the GitHub city when there is one, else the network
    /// estimate, else just the country of the time zone.
    pub fn suggestion(&self) -> (Place, Basis) {
        let mut place = self.system.clone();
        if let Some(github) = self.github.as_ref().filter(|p| p.city.is_some()) {
            place.city.clone_from(&github.city);
            place.country = github
                .country
                .or(place.country)
                .or_else(|| self.network.as_ref().and_then(|n| n.country));
            return (place, Basis::GitHub);
        }
        if let Some(network) = &self.network {
            return (
                Place {
                    timezone: place.timezone.or_else(|| network.timezone.clone()),
                    ..network.clone()
                },
                Basis::Network,
            );
        }
        let basis = if place.country.is_some() {
            Basis::TimeZone
        } else {
            Basis::Nothing
        };
        (place, basis)
    }
}

/// Short single-line text from an external answer.
fn clean(text: &str) -> Option<String> {
    let text: String = text.chars().filter(|c| !c.is_control()).collect();
    let text = text.trim();
    (!text.is_empty() && text.chars().count() <= 80).then(|| text.to_owned())
}

/// Reads a location written by hand (`Cusco, Perú`, `Peru`, `Cusco`).
/// Addresses, links and jokes with digits are not places.
pub fn parse_place(text: &str) -> Option<Place> {
    let text = clean(text)?;
    if text.contains("//") || text.contains('@') || text.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut parts: Vec<&str> = text
        .split([',', '/', '|', '-'])
        .map(str::trim)
        .filter(|p| p.chars().any(char::is_alphabetic))
        .collect();
    let country = parts.last().and_then(|p| country::code_for_name(p));
    if country.is_some() {
        parts.pop();
    }
    let city = parts.first().map(|c| (*c).to_owned());
    (city.is_some() || country.is_some()).then_some(Place {
        city,
        country,
        ..Place::default()
    })
}

fn parse_network(json: &Value) -> Option<Place> {
    let text = |key: &str| json.get(key).and_then(Value::as_str).and_then(clean);
    let place = Place {
        city: text("city"),
        region: text("region"),
        country: text("country_code").and_then(|c| country::normalize_code(&c)),
        timezone: text("timezone").filter(|z| timezone::valid(z)),
    };
    place.country.is_some().then_some(place)
}

impl Sentri {
    /// Gathers every clue. Never fails: what cannot be read is left out.
    pub async fn locate(&self) -> Clues {
        self.locate_at(ENDPOINT).await
    }

    async fn locate_at(&self, endpoint: &str) -> Clues {
        let username = self.config().github.username.clone().unwrap_or_default();
        let github = async {
            if username.is_empty() {
                return None;
            }
            let profile = self.github_profile_for(&username).await.ok()?;
            parse_place(profile.location.as_deref()?)
        };
        let (github, network) = tokio::join!(github, self.network_place(endpoint));
        let zone = timezone::detect();
        let (network, network_error) = match network {
            Ok(place) => (Some(place), None),
            Err(e) => (None, Some(e)),
        };
        Clues {
            github,
            network,
            network_error,
            system: Place {
                country: zone.as_deref().and_then(timezone::country),
                timezone: zone,
                ..Place::default()
            },
        }
    }

    async fn network_place(&self, endpoint: &str) -> Result<Place, String> {
        let url = Url::parse(endpoint).map_err(|e| e.to_string())?;
        let page = self.http().get(&url).await.map_err(|e| e.to_string())?;
        let json: Value = serde_json::from_slice(&page.body).map_err(|e| e.to_string())?;
        parse_network(&json).ok_or_else(|| "the service does not know this address".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn place(city: Option<&str>, country: Option<&'static str>) -> Place {
        Place {
            city: city.map(str::to_owned),
            country,
            ..Place::default()
        }
    }

    #[test]
    fn reads_places_written_by_hand() {
        assert_eq!(
            parse_place("Cusco, Perú"),
            Some(place(Some("Cusco"), Some("PE")))
        );
        assert_eq!(
            parse_place("Cusco - Cusco - Peru"),
            Some(place(Some("Cusco"), Some("PE")))
        );
        assert_eq!(parse_place("Peru"), Some(place(None, Some("PE"))));
        assert_eq!(parse_place("Cusco"), Some(place(Some("Cusco"), None)));
        for junk in [
            "203.0.113.7",
            "",
            "  ",
            "https://example.com",
            "me@example.com",
        ] {
            assert_eq!(parse_place(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn the_github_city_wins_over_the_provider_city() {
        let clues = Clues {
            github: Some(place(Some("Cusco"), None)),
            network: Some(place(Some("Lima"), Some("PE"))),
            network_error: None,
            system: Place {
                timezone: Some("America/Lima".into()),
                ..place(None, Some("PE"))
            },
        };
        let (best, basis) = clues.suggestion();
        assert_eq!(
            (best.label().as_str(), basis),
            ("Cusco, Peru", Basis::GitHub)
        );
        assert_eq!(best.timezone.as_deref(), Some("America/Lima"));

        let (best, basis) = Clues {
            github: None,
            ..clues.clone()
        }
        .suggestion();
        assert_eq!(
            (best.label().as_str(), basis),
            ("Lima, Peru", Basis::Network)
        );

        let offline = Clues {
            github: None,
            network: None,
            ..clues
        };
        assert_eq!(offline.suggestion().1, Basis::TimeZone);
        assert_eq!(
            offline.suggestion().0.city,
            None,
            "a zone does not tell the city"
        );
        assert_eq!(Clues::default().suggestion().1, Basis::Nothing);
    }

    #[tokio::test]
    async fn network_answers_and_failures() {
        let server = MockServer::start().await;
        Mock::given(path("/geo"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ip": "203.0.113.7", "city": "Lima", "region": "Lima Province",
                "country_code": "PE", "timezone": "America/Lima"
            })))
            .mount(&server)
            .await;
        Mock::given(path("/odd"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"city": "Lima"})))
            .mount(&server)
            .await;
        let config = crate::Config::parse("", std::path::Path::new("test")).unwrap();
        let store = sentri_storage::Store::in_memory().await.unwrap();
        let app = Sentri::with_store(config, store, true).unwrap();
        let clues = app.locate_at(&format!("{}/geo", server.uri())).await;
        assert_eq!(clues.network.unwrap().label(), "Lima, Peru");
        assert_eq!(clues.github, None, "no username configured");
        let clues = app.locate_at(&format!("{}/odd", server.uri())).await;
        assert!(clues.network.is_none() && clues.network_error.is_some());
    }
}
