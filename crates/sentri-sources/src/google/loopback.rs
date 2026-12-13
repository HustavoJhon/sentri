//! The temporary local HTTP server that receives Google's redirect after
//! you approve access in the browser (loopback IP redirect for installed
//! apps). It listens on `127.0.0.1` on a random port, answers only the
//! redirect, and closes as soon as it has an answer, on timeout, or when
//! dropped (cancel).

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

use super::GoogleError;
use super::oauth::same_state;

/// Largest request read from the browser.
const MAX_REQUEST: usize = 16 * 1024;

#[derive(Debug)]
pub struct Loopback {
    listener: TcpListener,
    port: u16,
}

/// What the browser sent to the redirect URI.
#[derive(Debug, PartialEq, Eq)]
enum Redirect {
    Code {
        code: String,
        state: String,
    },
    Error {
        error: String,
        state: Option<String>,
    },
    /// Not the redirect (a favicon, a stray visit).
    Other,
}

fn parse_request(head: &str) -> Redirect {
    let Some(target) = head
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|rest| rest.split(' ').next())
    else {
        return Redirect::Other;
    };
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Redirect::Other;
    };
    if url.path() != "/" {
        return Redirect::Other;
    }
    let get = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    match (get("code"), get("error"), get("state")) {
        (_, Some(error), state) => Redirect::Error { error, state },
        (Some(code), None, Some(state)) => Redirect::Code { code, state },
        _ => Redirect::Other,
    }
}

const PAGE: &str = "<!doctype html><meta charset=utf-8><title>SENTRI</title>\
<body style=\"font-family:sans-serif;background:#282828;color:#ebdbb2;padding:3em\">";

async fn answer(stream: &mut TcpStream, status: &str, message: &str) {
    let body = format!("{PAGE}<h1>SENTRI</h1><p>{message}</p></body>");
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n\r\n{body}",
        body.len()
    );
    // The browser may already be gone; nothing to do then.
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut buf = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    while buf.len() < MAX_REQUEST {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    String::from_utf8(buf).ok()
}

impl Loopback {
    /// Starts listening on a random free port of `127.0.0.1`.
    pub async fn bind() -> Result<Self, GoogleError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| GoogleError::Network(format!("cannot open a local port: {e}")))?;
        let port = listener
            .local_addr()
            .map_err(|e| GoogleError::Network(e.to_string()))?
            .port();
        Ok(Self { listener, port })
    }

    /// The redirect URI to register in the authorization request.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Waits for the redirect and returns the authorization code once its
    /// `state` matches. The server closes when this returns.
    pub async fn wait(self, state: &str, timeout: Duration) -> Result<String, GoogleError> {
        tokio::time::timeout(timeout, self.accept(state))
            .await
            .map_err(|_| GoogleError::Timeout)?
    }

    async fn accept(self, expected: &str) -> Result<String, GoogleError> {
        loop {
            let (mut stream, _) = self
                .listener
                .accept()
                .await
                .map_err(|e| GoogleError::Network(e.to_string()))?;
            let Some(head) = read_head(&mut stream).await else {
                continue;
            };
            match parse_request(&head) {
                Redirect::Other => answer(&mut stream, "404 Not Found", "Nothing here.").await,
                Redirect::Error { error, state } => {
                    if state.is_some_and(|s| same_state(expected, &s)) {
                        answer(
                            &mut stream,
                            "200 OK",
                            "Access was not granted. You can close this tab.",
                        )
                        .await;
                        return Err(GoogleError::Denied(error.chars().take(60).collect()));
                    }
                    answer(&mut stream, "400 Bad Request", "Unexpected request.").await;
                }
                Redirect::Code { code, state } => {
                    if !same_state(expected, &state) {
                        answer(
                            &mut stream,
                            "400 Bad Request",
                            "This answer does not match the request SENTRI made. Nothing was saved.",
                        )
                        .await;
                        return Err(GoogleError::StateMismatch);
                    }
                    answer(
                        &mut stream,
                        "200 OK",
                        "Google Calendar is connected. You can close this tab and go back to the terminal.",
                    )
                    .await;
                    return Ok(code);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_redirects() {
        assert_eq!(
            parse_request("GET /?state=s1&code=4/abc&scope=x HTTP/1.1\r\nHost: x\r\n\r\n"),
            Redirect::Code {
                code: "4/abc".into(),
                state: "s1".into()
            }
        );
        assert_eq!(
            parse_request("GET /?error=access_denied&state=s1 HTTP/1.1\r\n\r\n"),
            Redirect::Error {
                error: "access_denied".into(),
                state: Some("s1".into())
            }
        );
        assert_eq!(
            parse_request("GET /favicon.ico HTTP/1.1\r\n\r\n"),
            Redirect::Other
        );
        assert_eq!(
            parse_request("POST /?code=1&state=2 HTTP/1.1"),
            Redirect::Other
        );
        assert_eq!(
            parse_request("GET /?code=1 HTTP/1.1"),
            Redirect::Other,
            "no state"
        );
    }

    async fn visit(port: u16, target: &str) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn returns_the_code_when_state_matches_and_closes() {
        let server = Loopback::bind().await.unwrap();
        let port = server.port;
        assert!(server.redirect_uri().starts_with("http://127.0.0.1:"));
        let wait = tokio::spawn(server.wait("good-state", Duration::from_secs(5)));
        assert!(
            visit(port, "/favicon.ico")
                .await
                .starts_with("HTTP/1.1 404")
        );
        let page = visit(port, "/?state=good-state&code=the-code").await;
        assert!(page.starts_with("HTTP/1.1 200"));
        assert_eq!(wait.await.unwrap().unwrap(), "the-code");
        assert!(
            TcpStream::connect(("127.0.0.1", port)).await.is_err(),
            "server closed"
        );
    }

    #[tokio::test]
    async fn rejects_a_wrong_state_and_reports_denial() {
        let server = Loopback::bind().await.unwrap();
        let port = server.port;
        let wait = tokio::spawn(server.wait("expected", Duration::from_secs(5)));
        visit(port, "/?state=forged&code=stolen").await;
        assert!(matches!(
            wait.await.unwrap(),
            Err(GoogleError::StateMismatch)
        ));

        let server = Loopback::bind().await.unwrap();
        let port = server.port;
        let wait = tokio::spawn(server.wait("expected", Duration::from_secs(5)));
        visit(port, "/?error=access_denied&state=expected").await;
        assert!(matches!(wait.await.unwrap(), Err(GoogleError::Denied(e)) if e == "access_denied"));

        let server = Loopback::bind().await.unwrap();
        assert!(matches!(
            server.wait("x", Duration::from_millis(50)).await,
            Err(GoogleError::Timeout)
        ));
    }
}
