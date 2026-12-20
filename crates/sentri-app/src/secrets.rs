//! Credentials (the GitHub token, the Google Calendar refresh token): kept
//! in the operating system's secret store, never in SQLite, `config.toml`,
//! temporary files or logs.
//!
//! The store is the Secret Service on Linux (GNOME Keyring, `KWallet`…,
//! reached over D-Bus), the login Keychain on macOS and the Credential
//! Manager on Windows. Elsewhere (Android/Termux, the BSDs) it is reported
//! as unavailable and only `token_env` works. There is no plain-text
//! fallback.
//!
//! Precedence: the environment variable named by `[github] token_env`,
//! when set and not empty, wins over the stored token. It is an explicit,
//! per-process choice (a CI job, a test, a different account for one run);
//! the stored token is the everyday default.

use std::sync::{Arc, Mutex};

/// A secret that never prints itself: `Debug` shows `Token(<redacted>)`
/// and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(String);

impl Token {
    /// Trims surrounding whitespace; `None` when nothing is left or when
    /// the text cannot be a GitHub token (spaces or control characters
    /// inside, or longer than any real token).
    pub fn new(text: &str) -> Option<Self> {
        Self::with_limit(text, 255)
    }

    /// Like [`Token::new`] for longer credentials (Google allows refresh
    /// tokens of up to 512 bytes).
    pub fn long(text: &str) -> Option<Self> {
        Self::with_limit(text, 2048)
    }

    fn with_limit(text: &str, max: usize) -> Option<Self> {
        let text = text.trim();
        let plausible =
            !text.is_empty() && text.len() <= max && text.chars().all(|c| c.is_ascii_graphic());
        plausible.then(|| Self(text.to_owned()))
    }

    /// The value, for the `Authorization` header only.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

/// Where the token in use came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenSource {
    /// The environment variable with this name.
    Env(String),
    /// The system secret store.
    Keyring,
}

impl TokenSource {
    pub fn describe(&self) -> String {
        match self {
            Self::Env(name) => format!("environment variable {name}"),
            Self::Keyring => "system keyring".into(),
        }
    }
}

/// Whether the secret store can be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreStatus {
    Available,
    /// Present but locked: reading would show an unlock prompt, which a
    /// background sync never does.
    Locked,
    Unavailable(String),
}

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("the system keyring is not available: {0}")]
    Unavailable(String),
    #[error("the system keyring is locked; unlock it (log in to your desktop session) and retry")]
    Locked,
    #[error("the keyring prompt was dismissed")]
    Dismissed,
    #[error("system keyring: {0}")]
    Other(String),
}

/// What a stored credential is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    GitHub,
    GoogleCalendar,
}

impl Service {
    /// The `service` attribute of the keyring item.
    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", windows)),
        allow(dead_code)
    )]
    const fn attribute(self) -> &'static str {
        match self {
            Self::GitHub => "github-token",
            Self::GoogleCalendar => "google-calendar",
        }
    }

    /// The item label shown by Secret Service clients (Linux only).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    const fn label(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub token",
            Self::GoogleCalendar => "Google Calendar authorization",
        }
    }

    #[cfg_attr(
        not(any(target_os = "linux", target_os = "macos", windows)),
        allow(dead_code)
    )]
    fn token(self, text: &str) -> Option<Token> {
        match self {
            Self::GitHub => Token::new(text),
            Self::GoogleCalendar => Token::long(text),
        }
    }
}

/// The secret store SENTRI talks to.
#[derive(Clone)]
pub struct Secrets {
    backend: Backend,
}

#[derive(Clone)]
enum Backend {
    /// The operating system's store.
    System,
    /// In memory, for tests.
    Memory(Arc<Mutex<Vec<(Service, String, Token)>>>),
    /// No store (tests that must not touch the real keyring, or an explicit
    /// opt-out).
    Disabled,
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kind = match self.backend {
            Backend::System => "system",
            Backend::Memory(_) => "memory",
            Backend::Disabled => "disabled",
        };
        f.debug_struct("Secrets").field("backend", &kind).finish()
    }
}

impl Secrets {
    pub const fn system() -> Self {
        Self {
            backend: Backend::System,
        }
    }

    pub fn memory() -> Self {
        Self {
            backend: Backend::Memory(Arc::default()),
        }
    }

    pub const fn disabled() -> Self {
        Self {
            backend: Backend::Disabled,
        }
    }

    pub async fn status(&self) -> StoreStatus {
        match &self.backend {
            Backend::System => system::status().await,
            Backend::Memory(_) => StoreStatus::Available,
            Backend::Disabled => StoreStatus::Unavailable("disabled".into()),
        }
    }

    /// The GitHub token stored for `account`. `prompt` allows an unlock
    /// dialog (interactive commands only); without it a locked store
    /// answers [`SecretError::Locked`].
    pub async fn get(&self, account: &str, prompt: bool) -> Result<Option<Token>, SecretError> {
        self.get_for(Service::GitHub, account, prompt).await
    }

    /// Stores (or replaces) the GitHub token for `account`.
    pub async fn set(&self, account: &str, token: &Token) -> Result<(), SecretError> {
        self.set_for(Service::GitHub, account, token).await
    }

    /// Deletes the GitHub token for `account`; `false` when there was none.
    pub async fn remove(&self, account: &str) -> Result<bool, SecretError> {
        self.remove_for(Service::GitHub, account).await
    }

    /// The credential of `service` stored for `account`.
    pub async fn get_for(
        &self,
        service: Service,
        account: &str,
        prompt: bool,
    ) -> Result<Option<Token>, SecretError> {
        match &self.backend {
            Backend::System => system::get(service, account, prompt).await,
            Backend::Memory(m) => Ok(lock(m)
                .iter()
                .find(|(s, a, _)| *s == service && a == account)
                .map(|(_, _, t)| t.clone())),
            Backend::Disabled => Err(SecretError::Unavailable("disabled".into())),
        }
    }

    /// Stores (or replaces) the credential of `service` for `account`.
    pub async fn set_for(
        &self,
        service: Service,
        account: &str,
        token: &Token,
    ) -> Result<(), SecretError> {
        match &self.backend {
            Backend::System => system::set(service, account, token).await,
            Backend::Memory(m) => {
                let mut m = lock(m);
                m.retain(|(s, a, _)| !(*s == service && a == account));
                m.push((service, account.to_owned(), token.clone()));
                Ok(())
            }
            Backend::Disabled => Err(SecretError::Unavailable("disabled".into())),
        }
    }

    /// Deletes the credential of `service` for `account`; `false` when
    /// there was none.
    pub async fn remove_for(&self, service: Service, account: &str) -> Result<bool, SecretError> {
        match &self.backend {
            Backend::System => system::remove(service, account).await,
            Backend::Memory(m) => {
                let mut m = lock(m);
                let before = m.len();
                m.retain(|(s, a, _)| !(*s == service && a == account));
                Ok(m.len() != before)
            }
            Backend::Disabled => Err(SecretError::Unavailable("disabled".into())),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Item attributes: they identify one of SENTRI's credentials (`service`)
/// for one account.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "macos", windows)),
    allow(dead_code)
)]
const APPLICATION: &str = "sentri";

#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;

    use secret_service::{EncryptionType, Error, SecretService};

    use super::{APPLICATION, SecretError, Service, StoreStatus, Token};

    fn attributes(service: Service, account: &str) -> HashMap<&str, &str> {
        HashMap::from([
            ("application", APPLICATION),
            ("service", service.attribute()),
            ("account", account),
        ])
    }

    /// Maps errors without their details when they could echo data.
    #[expect(clippy::needless_pass_by_value, reason = "used as `map_err(map)`")]
    fn map(error: Error) -> SecretError {
        match error {
            Error::Locked => SecretError::Locked,
            Error::Prompt | Error::PromptDisconnected => SecretError::Dismissed,
            Error::Unavailable => SecretError::Unavailable(
                "no Secret Service provider (GNOME Keyring, KWallet…) on the session bus".into(),
            ),
            Error::NoResult => SecretError::Other("no such item".into()),
            Error::Crypto(what) => SecretError::Other(format!("encryption failed: {what}")),
            // D-Bus errors, and variants future versions may add.
            _ => SecretError::Unavailable("D-Bus session not reachable".into()),
        }
    }

    async fn connect() -> Result<SecretService<'static>, SecretError> {
        SecretService::connect(EncryptionType::Dh)
            .await
            .map_err(map)
    }

    pub async fn status() -> StoreStatus {
        let ss = match connect().await {
            Ok(ss) => ss,
            Err(SecretError::Unavailable(why) | SecretError::Other(why)) => {
                return StoreStatus::Unavailable(why);
            }
            Err(e) => return StoreStatus::Unavailable(e.to_string()),
        };
        match ss.get_default_collection().await {
            Ok(c) => match c.is_locked().await {
                Ok(true) => StoreStatus::Locked,
                Ok(false) => StoreStatus::Available,
                Err(e) => StoreStatus::Unavailable(map(e).to_string()),
            },
            Err(e) => StoreStatus::Unavailable(map(e).to_string()),
        }
    }

    pub async fn get(
        service: Service,
        account: &str,
        prompt: bool,
    ) -> Result<Option<Token>, SecretError> {
        let ss = connect().await?;
        let found = ss
            .search_items(attributes(service, account))
            .await
            .map_err(map)?;
        let item = match (found.unlocked.into_iter().next(), found.locked.first()) {
            (Some(item), _) => item,
            (None, Some(locked)) if prompt => {
                locked.unlock().await.map_err(map)?;
                let again = ss
                    .search_items(attributes(service, account))
                    .await
                    .map_err(map)?;
                let Some(item) = again.unlocked.into_iter().next() else {
                    return Err(SecretError::Locked);
                };
                item
            }
            (None, Some(_)) => return Err(SecretError::Locked),
            (None, None) => return Ok(None),
        };
        let bytes = item.get_secret().await.map_err(map)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| SecretError::Other("stored token is not text".into()))?;
        Ok(service.token(&text))
    }

    pub async fn set(service: Service, account: &str, token: &Token) -> Result<(), SecretError> {
        let ss = connect().await?;
        let collection = ss.get_default_collection().await.map_err(map)?;
        collection.ensure_unlocked().await.map_err(map)?;
        let label = format!("SENTRI {} ({account})", service.label());
        collection
            .create_item(
                &label,
                attributes(service, account),
                token.expose().as_bytes(),
                true,
                "text/plain",
            )
            .await
            .map_err(map)?;
        Ok(())
    }

    pub async fn remove(service: Service, account: &str) -> Result<bool, SecretError> {
        let ss = connect().await?;
        let found = ss
            .search_items(attributes(service, account))
            .await
            .map_err(map)?;
        let mut removed = false;
        for item in found.unlocked.iter().chain(&found.locked) {
            item.delete().await.map_err(map)?;
            removed = true;
        }
        Ok(removed)
    }
}

/// macOS Keychain and Windows Credential Manager, through `keyring-core`
/// stores. One item per credential and account: service
/// `sentri:<service>` (`sentri:github-token`), user the account.
#[cfg(any(target_os = "macos", windows))]
mod system {
    use std::sync::Arc;

    use keyring_core::{CredentialStore, Entry, Error};

    use super::{APPLICATION, SecretError, Service, StoreStatus, Token};

    fn store() -> Result<Arc<CredentialStore>, SecretError> {
        #[cfg(target_os = "macos")]
        let store = apple_native_keyring_store::keychain::Store::new();
        #[cfg(windows)]
        let store = windows_native_keyring_store::Store::new();
        store.map(|s| s as Arc<CredentialStore>).map_err(map)
    }

    fn entry(service: Service, account: &str) -> Result<Entry, SecretError> {
        let name = format!("{APPLICATION}:{}", service.attribute());
        // Windows: keep the credential on this machine, never roaming.
        #[cfg(windows)]
        let entry = Entry::new_in_store_with_modifiers(
            &store()?,
            &name,
            account,
            &std::collections::HashMap::from([("persistence", "Local")]),
        );
        #[cfg(not(windows))]
        let entry = Entry::new_in_store(&store()?, &name, account);
        entry.map_err(map)
    }

    fn map(e: Error) -> SecretError {
        match e {
            Error::NoStorageAccess(e) => SecretError::Unavailable(e.to_string()),
            other => SecretError::Other(other.to_string()),
        }
    }

    /// Both stores answer synchronously: keep them off the async workers.
    async fn blocking<T: Send + 'static>(
        f: impl FnOnce() -> Result<T, SecretError> + Send + 'static,
    ) -> Result<T, SecretError> {
        tokio::task::spawn_blocking(f)
            .await
            .map_err(|e| SecretError::Other(e.to_string()))?
    }

    #[allow(clippy::unused_async)] // the same signature as on Linux
    pub async fn status() -> StoreStatus {
        match store() {
            Ok(_) => StoreStatus::Available,
            Err(e) => StoreStatus::Unavailable(e.to_string()),
        }
    }

    pub async fn get(
        service: Service,
        account: &str,
        _prompt: bool,
    ) -> Result<Option<Token>, SecretError> {
        let account = account.to_owned();
        blocking(move || match entry(service, &account)?.get_password() {
            Ok(text) => Ok(service.token(&text)),
            Err(Error::NoEntry) => Ok(None),
            Err(e) => Err(map(e)),
        })
        .await
    }

    pub async fn set(service: Service, account: &str, token: &Token) -> Result<(), SecretError> {
        let (account, token) = (account.to_owned(), token.clone());
        blocking(move || {
            entry(service, &account)?
                .set_password(token.expose())
                .map_err(map)
        })
        .await
    }

    pub async fn remove(service: Service, account: &str) -> Result<bool, SecretError> {
        let account = account.to_owned();
        blocking(
            move || match entry(service, &account)?.delete_credential() {
                Ok(()) => Ok(true),
                Err(Error::NoEntry) => Ok(false),
                Err(e) => Err(map(e)),
            },
        )
        .await
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
#[allow(clippy::unused_async)] // the same signatures as the real stores
mod system {
    use super::{SecretError, Service, StoreStatus, Token};

    const WHY: &str = "this system has no supported keyring (use token_env)";

    pub async fn status() -> StoreStatus {
        StoreStatus::Unavailable(WHY.into())
    }

    pub async fn get(_: Service, _: &str, _: bool) -> Result<Option<Token>, SecretError> {
        Err(SecretError::Unavailable(WHY.into()))
    }

    pub async fn set(_: Service, _: &str, _: &Token) -> Result<(), SecretError> {
        Err(SecretError::Unavailable(WHY.into()))
    }

    pub async fn remove(_: Service, _: &str) -> Result<bool, SecretError> {
        Err(SecretError::Unavailable(WHY.into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_never_print_and_reject_garbage() {
        let token = Token::new("  ghp_abcdefghijklmnop \n").unwrap();
        assert_eq!(token.expose(), "ghp_abcdefghijklmnop");
        assert_eq!(format!("{token:?}"), "Token(<redacted>)");
        assert_eq!(format!("{:?}", Some(token)), "Some(Token(<redacted>))");
        assert!(Token::new("").is_none());
        assert!(Token::new("two words").is_none());
        assert!(Token::new(&"x".repeat(300)).is_none());
    }

    #[tokio::test]
    async fn memory_store_sets_gets_and_removes_per_account() {
        let secrets = Secrets::memory();
        let token = Token::new("ghp_one").unwrap();
        secrets.set("me", &token).await.unwrap();
        assert_eq!(secrets.get("me", false).await.unwrap(), Some(token));
        assert_eq!(secrets.get("other", false).await.unwrap(), None);
        assert!(secrets.remove("me").await.unwrap());
        assert!(!secrets.remove("me").await.unwrap());
        assert_eq!(secrets.get("me", false).await.unwrap(), None);
        assert!(format!("{secrets:?}").contains("memory"));
    }

    #[tokio::test]
    async fn services_are_kept_apart() {
        let secrets = Secrets::memory();
        let github = Token::new("ghp_one").unwrap();
        let google = Token::long(&format!("1//{}", "a".repeat(500))).unwrap();
        secrets.set("me", &github).await.unwrap();
        secrets
            .set_for(Service::GoogleCalendar, "me", &google)
            .await
            .unwrap();
        assert_eq!(secrets.get("me", false).await.unwrap(), Some(github));
        assert_eq!(
            secrets
                .get_for(Service::GoogleCalendar, "me", false)
                .await
                .unwrap(),
            Some(google)
        );
        assert!(
            secrets
                .remove_for(Service::GoogleCalendar, "me")
                .await
                .unwrap()
        );
        assert!(
            secrets.get("me", false).await.unwrap().is_some(),
            "GitHub kept"
        );
    }

    #[tokio::test]
    async fn disabled_store_says_so() {
        let secrets = Secrets::disabled();
        assert!(matches!(
            secrets.status().await,
            StoreStatus::Unavailable(_)
        ));
        assert!(secrets.get("me", false).await.is_err());
    }
}
