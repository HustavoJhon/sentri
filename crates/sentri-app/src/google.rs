//! The Google Cloud OAuth client SENTRI uses, and the setup diagnosis.
//!
//! The client (a "Desktop app" OAuth client you create in your own Google
//! Cloud project) comes from `SENTRI_GOOGLE_CLIENT_ID` /
//! `SENTRI_GOOGLE_CLIENT_SECRET`, or from the JSON file Google lets you
//! download. Google documents that the secret of an installed app is not
//! confidential; SENTRI still never prints it. It is not your personal
//! authorization: that is the refresh token, kept in the system keyring.

use std::path::{Path, PathBuf};

use sentri_sources::google::Secret;
use sentri_sources::google::oauth::ClientCredentials;
use serde_json::Value;

pub const CLIENT_ID_ENV: &str = "SENTRI_GOOGLE_CLIENT_ID";
pub const CLIENT_SECRET_ENV: &str = "SENTRI_GOOGLE_CLIENT_SECRET";

/// Where the OAuth client came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientSource {
    Env,
    File(PathBuf),
}

impl ClientSource {
    pub fn describe(&self) -> String {
        match self {
            Self::Env => format!("environment ({CLIENT_ID_ENV})"),
            Self::File(path) => path.display().to_string(),
        }
    }
}

fn plausible_client_id(id: &str) -> bool {
    id.ends_with(".apps.googleusercontent.com") && !id.contains(char::is_whitespace)
}

/// The OAuth client: the environment wins over the file. `env` reads a
/// variable (tests pass their own).
pub fn load_client(
    path: &Path,
    env: impl Fn(&str) -> Option<String>,
) -> Result<(ClientCredentials, ClientSource), String> {
    let value = |name: &str| {
        env(name)
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
    };
    if let Some(id) = value(CLIENT_ID_ENV) {
        if !plausible_client_id(&id) {
            return Err(format!(
                "{CLIENT_ID_ENV} does not look like a Google OAuth client id (…apps.googleusercontent.com)"
            ));
        }
        let credentials = ClientCredentials {
            client_id: id,
            client_secret: value(CLIENT_SECRET_ENV).map(Secret::new),
        };
        return Ok((credentials, ClientSource::Env));
    }
    let text = std::fs::read_to_string(path).map_err(|_| {
        format!(
            "no Google OAuth client: set {CLIENT_ID_ENV} (and {CLIENT_SECRET_ENV}) or save the \
             Desktop app JSON as {}; see docs/calendar.md",
            path.display()
        )
    })?;
    let parsed: Value =
        serde_json::from_str(&text).map_err(|_| format!("{} is not valid JSON", path.display()))?;
    let installed = &parsed["installed"];
    let id = installed["client_id"]
        .as_str()
        .filter(|id| plausible_client_id(id))
        .ok_or_else(|| {
            format!(
                "{} is not a \"Desktop app\" OAuth client (no installed.client_id)",
                path.display()
            )
        })?;
    Ok((
        ClientCredentials {
            client_id: id.to_owned(),
            client_secret: installed["client_secret"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(Secret::new),
        },
        ClientSource::File(path.to_path_buf()),
    ))
}

/// One check of the diagnosis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub ok: bool,
    pub label: String,
    pub detail: String,
}

/// Result of [`diagnose`]. It never contacts Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub credentials_path: PathBuf,
    pub checks: Vec<Check>,
    pub next_steps: Vec<String>,
}

/// Default location of the OAuth client file.
pub fn default_credentials_path() -> PathBuf {
    directories::ProjectDirs::from("", "", "sentri").map_or_else(
        || PathBuf::from("google-oauth.json"),
        |d| d.config_dir().join("google-oauth.json"),
    )
}

fn check(ok: bool, label: &str, detail: impl Into<String>) -> Check {
    Check {
        ok,
        label: label.into(),
        detail: detail.into(),
    }
}

/// Inspects the OAuth client setup without ever printing secrets.
pub fn diagnose(credentials: &Path) -> Diagnosis {
    diagnose_with(credentials, |name| std::env::var(name).ok())
}

pub fn diagnose_with(credentials: &Path, env: impl Fn(&str) -> Option<String>) -> Diagnosis {
    let mut checks = Vec::new();
    let mut next = Vec::new();
    if let Some(id) = env(CLIENT_ID_ENV).filter(|v| !v.trim().is_empty()) {
        let ok = plausible_client_id(id.trim());
        checks.push(check(
            ok,
            "OAuth client (environment)",
            if ok {
                format!("{CLIENT_ID_ENV} set; it takes precedence over the file")
            } else {
                format!("{CLIENT_ID_ENV} is not a Google client id")
            },
        ));
        next.push("Run `sentri calendar auth connect` to authorize SENTRI.".into());
        return Diagnosis {
            credentials_path: credentials.to_path_buf(),
            checks,
            next_steps: next,
        };
    }
    let exists = credentials.is_file();
    checks.push(check(
        exists,
        "OAuth client file",
        if exists {
            credentials.display().to_string()
        } else {
            format!("missing: {}", credentials.display())
        },
    ));
    if exists {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(credentials).map_or(0, |m| m.permissions().mode() & 0o777);
            // No permission bits for group or others.
            let group_or_others = 0o077;
            let private = mode & group_or_others == 0;
            checks.push(check(
                private,
                "Private permissions",
                format!("{mode:o} (expected 600)"),
            ));
            if !private {
                next.push(format!("chmod 600 {}", credentials.display()));
            }
        }
        let parsed = std::fs::read_to_string(credentials)
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let installed = parsed.as_ref().and_then(|v| v.get("installed"));
        let has_client = installed
            .and_then(|i| i.get("client_id"))
            .and_then(Value::as_str)
            .is_some_and(|id| id.ends_with(".apps.googleusercontent.com"));
        let has_secret = installed.and_then(|i| i.get("client_secret")).is_some();
        checks.push(check(
            parsed.is_some(),
            "Valid JSON",
            if parsed.is_some() {
                "yes"
            } else {
                "the file is not valid JSON"
            },
        ));
        checks.push(check(
            has_client && has_secret,
            "Desktop app client",
            if has_client && has_secret {
                "client id and secret present (not shown)"
            } else {
                "expected an \"installed\" (Desktop app) OAuth client"
            },
        ));
        if !(has_client && has_secret) {
            next.push(
                "Create OAuth credentials of type \"Desktop app\" and download the JSON.".into(),
            );
        }
    } else {
        next.push(
            "Google Cloud Console: create a project and enable the Google Calendar API.".into(),
        );
        next.push("Create OAuth credentials of type \"Desktop app\" and download the JSON.".into());
        next.push(format!(
            "Save it as {} with permissions 600.",
            credentials.display()
        ));
    }
    next.push("Run `sentri calendar auth connect` to authorize SENTRI.".into());
    Diagnosis {
        credentials_path: credentials.to_path_buf(),
        checks,
        next_steps: next,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_credentials_explain_the_setup() {
        let d = diagnose_with(Path::new("/nonexistent/google-oauth.json"), |_| None);
        assert!(!d.checks[0].ok);
        assert!(d.next_steps.iter().any(|s| s.contains("Desktop app")));
    }

    #[test]
    fn valid_credentials_are_checked_without_showing_the_secret() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("google-oauth.json");
        std::fs::write(
            &path,
            r#"{"installed":{"client_id":"123.apps.googleusercontent.com","client_secret":"s3cret"}}"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        }
        let d = diagnose_with(&path, |_| None);
        let text = format!("{d:?}");
        assert!(!text.contains("s3cret"), "secrets are never exposed");
        assert!(
            d.checks
                .iter()
                .any(|c| c.label == "Desktop app client" && c.ok)
        );
        #[cfg(unix)]
        assert!(d.next_steps.iter().any(|s| s.starts_with("chmod 600")));
    }

    #[test]
    fn loads_the_client_from_env_first_then_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("google-oauth.json");
        assert!(
            load_client(&path, |_| None)
                .unwrap_err()
                .contains(CLIENT_ID_ENV)
        );

        std::fs::write(
            &path,
            r#"{"installed":{"client_id":"123.apps.googleusercontent.com","client_secret":"s3cret"}}"#,
        )
        .unwrap();
        let (file, source) = load_client(&path, |_| None).unwrap();
        assert_eq!(file.client_id, "123.apps.googleusercontent.com");
        assert_eq!(file.client_secret.as_ref().unwrap().expose(), "s3cret");
        assert_eq!(source, ClientSource::File(path.clone()));
        assert!(!format!("{file:?}").contains("s3cret"));

        let env = |name: &str| match name {
            CLIENT_ID_ENV => Some("999.apps.googleusercontent.com".to_owned()),
            _ => None,
        };
        let (from_env, source) = load_client(&path, env).unwrap();
        assert_eq!(from_env.client_id, "999.apps.googleusercontent.com");
        assert!(from_env.client_secret.is_none());
        assert_eq!(source, ClientSource::Env);
        assert!(load_client(&path, |_| Some("not-a-client".into())).is_err());

        std::fs::write(
            &path,
            r#"{"web":{"client_id":"1.apps.googleusercontent.com"}}"#,
        )
        .unwrap();
        assert!(
            load_client(&path, |_| None)
                .unwrap_err()
                .contains("Desktop app")
        );
    }
}
