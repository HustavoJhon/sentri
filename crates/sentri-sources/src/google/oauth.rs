//! OAuth 2.0 for installed apps: authorization code with PKCE (S256), a
//! random `state` against CSRF, and a loopback redirect.

use chrono::{DateTime, Duration, Utc};
use sha2::{Digest, Sha256};
use url::Url;

use super::{Endpoints, GoogleError, Secret, base64url, json};

/// The only permission SENTRI asks for: view and edit events on your
/// calendars. No Gmail, Drive, contacts or profile.
pub const SCOPE: &str = "https://www.googleapis.com/auth/calendar.events";

/// The OAuth client of a Google Cloud "Desktop app". Google documents that
/// the secret of an installed app cannot be kept confidential; it is still
/// never printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientCredentials {
    pub client_id: String,
    pub client_secret: Option<Secret>,
}

fn random(len: usize) -> Result<Vec<u8>, GoogleError> {
    let mut bytes = vec![0; len];
    getrandom::fill(&mut bytes)
        .map_err(|e| GoogleError::Invalid(format!("no system randomness: {e}")))?;
    Ok(bytes)
}

/// PKCE (RFC 7636): the verifier stays here, the challenge goes to Google.
#[derive(Clone)]
pub struct Pkce {
    verifier: Secret,
    pub challenge: String,
}

impl std::fmt::Debug for Pkce {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pkce")
            .field("challenge", &self.challenge)
            .finish_non_exhaustive()
    }
}

impl Pkce {
    pub fn new() -> Result<Self, GoogleError> {
        // 32 random bytes = 43 base64url characters, within 43..=128.
        Ok(Self::from_verifier(&base64url(&random(32)?)))
    }

    fn from_verifier(verifier: &str) -> Self {
        Self {
            challenge: base64url(&Sha256::digest(verifier.as_bytes())),
            verifier: Secret::new(verifier),
        }
    }

    pub const fn verifier(&self) -> &Secret {
        &self.verifier
    }
}

/// A fresh, unguessable `state` value.
pub fn new_state() -> Result<String, GoogleError> {
    Ok(base64url(&random(32)?))
}

/// Compares `state` values without leaking timing.
pub fn same_state(expected: &str, received: &str) -> bool {
    expected.len() == received.len()
        && expected
            .bytes()
            .zip(received.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// The consent page to open in the browser.
pub fn authorization_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    pkce: &Pkce,
    state: &str,
) -> Url {
    let mut url = endpoints.authorize.clone();
    url.query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPE)
        .append_pair("code_challenge", &pkce.challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state);
    url
}

/// Tokens Google returned. Only the refresh token is kept (in the system
/// keyring, by the caller); the access token lives in memory.
#[derive(Debug, Clone)]
pub struct Tokens {
    pub access: Secret,
    pub expires_at: DateTime<Utc>,
    /// Sent on the first authorization of an installed app.
    pub refresh: Option<Secret>,
    /// Space-separated scopes actually granted.
    pub scope: Option<String>,
}

fn tokens(body: &serde_json::Value, now: DateTime<Utc>) -> Result<Tokens, GoogleError> {
    let access = body["access_token"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| GoogleError::Invalid("no access token in the answer".into()))?;
    let expires_in = body["expires_in"]
        .as_i64()
        .unwrap_or(3600)
        .clamp(60, 86_400);
    Ok(Tokens {
        access: Secret::new(access),
        // A minute early, so a request never starts with an expiring token.
        expires_at: now + Duration::seconds(expires_in - 60),
        refresh: body["refresh_token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(Secret::new),
        scope: body["scope"].as_str().map(str::to_owned),
    })
}

fn client_form<'a>(client: &'a ClientCredentials, form: &mut Vec<(&'static str, &'a str)>) {
    form.push(("client_id", &client.client_id));
    if let Some(secret) = &client.client_secret {
        form.push(("client_secret", secret.expose()));
    }
}

/// Exchanges the authorization code (with the PKCE verifier).
pub async fn exchange_code(
    http: &reqwest::Client,
    endpoints: &Endpoints,
    client: &ClientCredentials,
    code: &str,
    pkce: &Pkce,
    redirect_uri: &str,
    now: DateTime<Utc>,
) -> Result<Tokens, GoogleError> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("code_verifier", pkce.verifier().expose()),
        ("redirect_uri", redirect_uri),
    ];
    client_form(client, &mut form);
    let body = json(
        http.post(endpoints.token.clone())
            .form(&form)
            .send()
            .await?,
    )
    .await?;
    tokens(&body, now)
}

/// A new access token from the refresh token. [`GoogleError::InvalidGrant`]
/// means the authorization expired or was revoked.
pub async fn refresh(
    http: &reqwest::Client,
    endpoints: &Endpoints,
    client: &ClientCredentials,
    refresh_token: &Secret,
    now: DateTime<Utc>,
) -> Result<Tokens, GoogleError> {
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token.expose()),
    ];
    client_form(client, &mut form);
    let body = json(
        http.post(endpoints.token.clone())
            .form(&form)
            .send()
            .await?,
    )
    .await?;
    tokens(&body, now)
}

/// Revokes a token (and with a refresh token, the whole authorization). A
/// token Google no longer knows counts as revoked.
pub async fn revoke(
    http: &reqwest::Client,
    endpoints: &Endpoints,
    token: &Secret,
) -> Result<(), GoogleError> {
    let response = http
        .post(endpoints.revoke.clone())
        .form(&[("token", token.expose())])
        .send()
        .await?;
    match json(response).await {
        Ok(_) | Err(GoogleError::InvalidGrant | GoogleError::Refused { status: 400, .. }) => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_follows_rfc_7636() {
        // BASE64URL(SHA256(verifier)), checked with Python's hashlib/base64.
        let p = Pkce::from_verifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r-wW1gFWFOEjXk");
        assert_eq!(p.challenge, "NPsYzawS-__wqk67X9gyb4dr3JBo3hnlEi5MNyD5jX0");
        let fresh = Pkce::new().unwrap();
        let v = fresh.verifier().expose();
        assert_eq!(v.len(), 43);
        assert!(
            v.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_ne!(Pkce::new().unwrap().challenge, fresh.challenge);
        assert!(!format!("{fresh:?}").contains(v), "verifier not in Debug");
    }

    #[test]
    fn state_is_random_and_compared_exactly() {
        let a = new_state().unwrap();
        let b = new_state().unwrap();
        assert_ne!(a, b);
        assert!(same_state(&a, &a));
        assert!(!same_state(&a, &b));
        assert!(!same_state(&a, &a[1..]));
    }

    #[test]
    fn authorization_url_asks_only_for_calendar_events() {
        let pkce = Pkce::new().unwrap();
        let url = authorization_url(
            &Endpoints::default(),
            "client.apps.googleusercontent.com",
            "http://127.0.0.1:4567",
            &pkce,
            "xyz",
        );
        let q: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(url.host_str(), Some("accounts.google.com"));
        assert_eq!(q["scope"], SCOPE);
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["code_challenge"], pkce.challenge);
        assert_eq!(q["state"], "xyz");
        assert_eq!(q["redirect_uri"], "http://127.0.0.1:4567");
        assert_eq!(q["response_type"], "code");
        assert!(!url.as_str().contains(pkce.verifier().expose()));
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use wiremock::matchers::{body_string_contains, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn endpoints(server: &MockServer) -> Endpoints {
        let base = Url::parse(&server.uri()).unwrap();
        Endpoints {
            authorize: base.join("/auth").unwrap(),
            token: base.join("/token").unwrap(),
            revoke: base.join("/revoke").unwrap(),
            calendar: base.join("/calendar/v3/").unwrap(),
        }
    }

    fn client() -> ClientCredentials {
        ClientCredentials {
            client_id: "id.apps.googleusercontent.com".into(),
            client_secret: Some(Secret::new("desktop-secret")),
        }
    }

    #[tokio::test]
    async fn exchanges_the_code_with_the_verifier() {
        let server = MockServer::start().await;
        let pkce = Pkce::new().unwrap();
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("grant_type=authorization_code"))
            .and(body_string_contains("code=the-code"))
            .and(body_string_contains(format!(
                "code_verifier={}",
                pkce.verifier().expose()
            )))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "ya29.access", "expires_in": 3599,
                "refresh_token": "1//refresh", "scope": SCOPE, "token_type": "Bearer"
            })))
            .expect(1)
            .mount(&server)
            .await;
        let now = Utc::now();
        let t = exchange_code(
            &super::super::client().unwrap(),
            &endpoints(&server),
            &client(),
            "the-code",
            &pkce,
            "http://127.0.0.1:1",
            now,
        )
        .await
        .unwrap();
        assert_eq!(t.access.expose(), "ya29.access");
        assert_eq!(t.refresh.as_ref().unwrap().expose(), "1//refresh");
        assert_eq!(t.expires_at, now + Duration::seconds(3539));
        let debug = format!("{t:?}");
        assert!(!debug.contains("ya29") && !debug.contains("1//"), "{debug}");
    }

    #[tokio::test]
    async fn refresh_and_expired_authorization() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("refresh_token=good"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "ya29.new", "expires_in": 3599
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .and(body_string_contains("refresh_token=expired"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "invalid_grant", "error_description": "Token has been expired or revoked."
            })))
            .mount(&server)
            .await;
        let http = super::super::client().unwrap();
        let ep = endpoints(&server);
        let t = refresh(&http, &ep, &client(), &Secret::new("good"), Utc::now())
            .await
            .unwrap();
        assert_eq!(t.access.expose(), "ya29.new");
        assert!(t.refresh.is_none());
        let expired = refresh(&http, &ep, &client(), &Secret::new("expired"), Utc::now()).await;
        assert!(matches!(expired, Err(GoogleError::InvalidGrant)));
    }

    #[tokio::test]
    async fn revokes_and_tolerates_unknown_tokens() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .and(body_string_contains("token=known"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .and(body_string_contains("token=unknown"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"error": "invalid_token"})),
            )
            .mount(&server)
            .await;
        let http = super::super::client().unwrap();
        let ep = endpoints(&server);
        revoke(&http, &ep, &Secret::new("known")).await.unwrap();
        revoke(&http, &ep, &Secret::new("unknown")).await.unwrap();
    }
}
