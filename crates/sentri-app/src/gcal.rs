//! Google Calendar: authorization, synchronization and the remote actions
//! you confirm.
//!
//! - The refresh token lives in the system keyring; the access token only
//!   in memory. Nothing secret reaches SQLite, the config or the logs.
//! - Google → SENTRI is incremental (`syncToken`) after a first sync of a
//!   window; a 410 starts a full one. Local changes are never overwritten.
//! - SENTRI → Google happens only through [`Sentri::publish_entry`] and
//!   [`Sentri::delete_entry_in_google`], which the interfaces call after an
//!   explicit confirmation. Nothing here deletes or edits in Google on its
//!   own.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use sentri_core::CalendarEntry;
use sentri_core::calendar::{Field, SyncState, google_event_id};
use sentri_core::calendar_sync::RemoteEvent;
use sentri_sources::google::calendar::{CalendarApi, Listing};
use sentri_sources::google::loopback::Loopback;
use sentri_sources::google::oauth::{self, ClientCredentials, Pkce};
use sentri_sources::google::{Endpoints, GoogleError, Http, Secret};
use sentri_storage::{Applied, CalendarSync, EntryConflict};
use url::Url;

use crate::google::{ClientSource, load_client};
use crate::secrets::{SecretError, Service, StoreStatus, Token};
use crate::{AppError, Sentri};

/// Keyring account of the Google authorization (one Google account).
const ACCOUNT: &str = "default";
/// How long the browser consent may take.
const CONSENT_TIMEOUT: StdDuration = StdDuration::from_secs(300);
/// Safety net against a server that never ends a listing.
const MAX_PAGES: usize = 400;

type Env = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;
/// The access token and when it stops being valid.
type Access = Option<(Secret, DateTime<Utc>)>;

/// Google endpoints, the HTTP client and the in-memory access token.
#[derive(Clone)]
pub struct GoogleContext {
    endpoints: Endpoints,
    http: Option<Http>,
    access: Arc<Mutex<Access>>,
    /// One sync at a time (manual and automatic share the sync token).
    sync_lock: Arc<tokio::sync::Mutex<()>>,
    env: Env,
}

impl std::fmt::Debug for GoogleContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GoogleContext")
            .field("endpoints", &self.endpoints)
            .finish_non_exhaustive()
    }
}

impl Default for GoogleContext {
    fn default() -> Self {
        Self::new(
            Endpoints::default(),
            Arc::new(|name| std::env::var(name).ok()),
        )
    }
}

impl GoogleContext {
    fn new(endpoints: Endpoints, env: Env) -> Self {
        Self {
            endpoints,
            http: sentri_sources::google::client().ok(),
            access: Arc::default(),
            sync_lock: Arc::default(),
            env,
        }
    }

    fn http(&self) -> Result<&Http, AppError> {
        self.http
            .as_ref()
            .ok_or_else(|| AppError::Calendar("could not start an HTTPS client".into()))
    }

    fn cached(&self, now: DateTime<Utc>) -> Option<Secret> {
        let guard = self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .as_ref()
            .filter(|(_, until)| *until > now)
            .map(|(t, _)| t.clone())
    }

    fn remember(&self, token: Access) {
        *self
            .access
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = token;
    }
}

/// Whether SENTRI holds a Google authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connection {
    Connected,
    NotConnected,
    /// The keyring could not be read without a prompt (locked, missing).
    Unknown(String),
}

/// Everything the interfaces show about the integration. Built from local
/// state only: no request to Google.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoogleStatus {
    pub client: Result<ClientSource, String>,
    pub keyring: StoreStatus,
    pub connection: Connection,
    pub calendar_id: String,
    pub sync: CalendarSync,
    /// Entries changed here, in conflict, or deleted in Google.
    pub pending: usize,
    /// When the next automatic sync may run (`None`: off).
    pub next_auto: Option<DateTime<Utc>>,
}

impl GoogleStatus {
    pub fn is_connected(&self) -> bool {
        self.connection == Connection::Connected
    }
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GoogleSyncReport {
    pub applied: Applied,
    /// It read the whole window (first sync, or Google asked for it).
    pub full: bool,
    pub pages: usize,
    /// Events Google sent that could not be read.
    pub skipped: usize,
    /// Set when an automatic sync did not run, with the reason.
    pub not_run: Option<String>,
}

/// Who started a sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncTrigger {
    /// You asked: the keyring may prompt to unlock.
    Manual,
    /// The timer: silent, skipped when not due, offline or locked.
    Auto,
}

/// What publishing did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Published {
    Created,
    Updated,
    /// Nothing to send: Google already has this version.
    AlreadySynced,
}

/// Retry delay after `failures` consecutive failures: 2, 4, 8… minutes, at
/// most 6 hours.
fn backoff(failures: i64) -> Duration {
    let exponent = u32::try_from(failures.clamp(1, 10)).unwrap_or(1);
    Duration::minutes(2_i64.pow(exponent)).min(Duration::hours(6))
}

/// The fields as Google will store them: a timed event without its own
/// zone is sent in `zone`.
fn outgoing(entry: &CalendarEntry, zone: &str) -> sentri_core::calendar::EventFields {
    let mut fields = entry.fields();
    if !fields.all_day && fields.time_zone.is_none() {
        fields.time_zone = Some(zone.to_owned());
    }
    fields
}

fn secret_error(e: &SecretError) -> AppError {
    AppError::Calendar(format!("Google authorization: {e}"))
}

impl Sentri {
    /// Points Google requests at `endpoints` and reads the OAuth client
    /// variables through `env` (tests).
    #[must_use]
    pub fn with_google(
        mut self,
        endpoints: Endpoints,
        env: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        self.google = GoogleContext::new(endpoints, Arc::new(env));
        self
    }

    fn google_client(&self) -> Result<(ClientCredentials, ClientSource), AppError> {
        let env = Arc::clone(&self.google.env);
        load_client(&self.config().calendar.credentials_path(), move |n| env(n))
            .map_err(AppError::Calendar)
    }

    fn calendar_api(&self) -> Result<CalendarApi, AppError> {
        Ok(CalendarApi::new(
            self.google.http()?.clone(),
            self.google.endpoints.calendar.clone(),
        ))
    }

    fn calendar_id(&self) -> String {
        self.config().calendar.google_calendar.trim().to_owned()
    }

    /// The zone for timed events written without one: `[profile] timezone`,
    /// else the system zone. Never assumed to be UTC.
    pub fn default_zone(&self) -> Result<String, AppError> {
        self.config()
            .profile
            .timezone
            .clone()
            .filter(|z| sentri_core::zone::parse(z).is_ok())
            .or_else(|| crate::timezone::detect().filter(|z| sentri_core::zone::parse(z).is_ok()))
            .ok_or_else(|| {
                AppError::Calendar(
                    "unknown local time zone: set [profile] timezone (e.g. America/Lima)".into(),
                )
            })
    }

    /// The state of the integration, from local data only.
    pub async fn google_status(&self) -> Result<GoogleStatus, AppError> {
        let config = self.config();
        let calendar_id = self.calendar_id();
        let sync = self.store().calendar_sync(&calendar_id).await?;
        let keyring = self.secrets().status().await;
        let connection = if self.google.cached(Utc::now()).is_some() {
            Connection::Connected
        } else {
            match keyring {
                StoreStatus::Available => {
                    match self
                        .secrets()
                        .get_for(Service::GoogleCalendar, ACCOUNT, false)
                        .await
                    {
                        Ok(Some(_)) => Connection::Connected,
                        Ok(None) => Connection::NotConnected,
                        Err(e) => Connection::Unknown(e.to_string()),
                    }
                }
                StoreStatus::Locked => Connection::Unknown("the system keyring is locked".into()),
                StoreStatus::Unavailable(ref why) => Connection::Unknown(why.clone()),
            }
        };
        let interval = config.calendar.auto_sync_minutes;
        let next_auto = (interval > 0 && connection == Connection::Connected).then(|| {
            let due = sync
                .last_success_at
                .map_or_else(Utc::now, |t| t + Duration::minutes(i64::from(interval)));
            sync.retry_at.map_or(due, |r| r.max(due))
        });
        Ok(GoogleStatus {
            client: self
                .google_client()
                .map(|(_, source)| source)
                .map_err(|e| e.to_string()),
            keyring,
            connection,
            calendar_id,
            pending: self.store().pending_entries().await?.len(),
            sync,
            next_auto,
        })
    }

    /// Authorizes SENTRI: opens Google's consent page (through `open`,
    /// which receives the URL to open or print), waits for the redirect on
    /// a temporary local port, checks `state`, exchanges the code with PKCE
    /// and stores the refresh token in the keyring. Dropping the future
    /// cancels it and closes the local server.
    pub async fn connect_google(&self, open: impl FnOnce(&Url) + Send) -> Result<(), AppError> {
        let (client, _) = self.google_client()?;
        if let StoreStatus::Unavailable(why) = self.secrets().status().await {
            return Err(AppError::Calendar(format!(
                "the system keyring is not available ({why}); SENTRI only keeps the Google \
                 authorization there"
            )));
        }
        let server = Loopback::bind().await?;
        let redirect = server.redirect_uri();
        let pkce = Pkce::new()?;
        let state = oauth::new_state()?;
        let url = oauth::authorization_url(
            &self.google.endpoints,
            &client.client_id,
            &redirect,
            &pkce,
            &state,
        );
        open(&url);
        let code = server.wait(&state, CONSENT_TIMEOUT).await?;
        let http = self.google.http()?;
        let tokens = oauth::exchange_code(
            http,
            &self.google.endpoints,
            &client,
            &code,
            &pkce,
            &redirect,
            Utc::now(),
        )
        .await?;
        if let Some(scope) = &tokens.scope
            && !scope.split(' ').any(|s| s == oauth::SCOPE)
        {
            let _ = oauth::revoke(http, &self.google.endpoints, &tokens.access).await;
            return Err(AppError::Calendar(
                "Google did not grant access to calendar events; nothing was saved".into(),
            ));
        }
        let refresh = tokens
            .refresh
            .as_ref()
            .and_then(|r| Token::long(r.expose()))
            .ok_or_else(|| {
                AppError::Calendar("Google did not return a refresh token; try again".into())
            })?;
        self.secrets()
            .set_for(Service::GoogleCalendar, ACCOUNT, &refresh)
            .await
            .map_err(|e| secret_error(&e))?;
        self.google
            .remember(Some((tokens.access, tokens.expires_at)));
        Ok(())
    }

    /// Forgets the authorization: revokes it in Google when `revoke` (the
    /// interfaces confirm first), then deletes it from the keyring. Events
    /// already in SENTRI stay. Returns whether Google confirmed the
    /// revocation.
    pub async fn disconnect_google(&self, revoke: bool) -> Result<bool, AppError> {
        let stored = self
            .secrets()
            .get_for(Service::GoogleCalendar, ACCOUNT, true)
            .await
            .map_err(|e| secret_error(&e))?;
        let mut revoked = false;
        if revoke && let Some(token) = &stored {
            let http = self.google.http()?;
            oauth::revoke(http, &self.google.endpoints, &Secret::new(token.expose())).await?;
            revoked = true;
        }
        self.secrets()
            .remove_for(Service::GoogleCalendar, ACCOUNT)
            .await
            .map_err(|e| secret_error(&e))?;
        self.google.remember(None);
        self.store().reset_calendar_sync().await?;
        Ok(revoked)
    }

    /// A valid access token: the cached one, or a new one from the refresh
    /// token. `interactive` allows a keyring unlock prompt.
    async fn access_token(&self, interactive: bool) -> Result<Secret, AppError> {
        let now = Utc::now();
        if let Some(token) = self.google.cached(now) {
            return Ok(token);
        }
        let refresh = self
            .secrets()
            .get_for(Service::GoogleCalendar, ACCOUNT, interactive)
            .await
            .map_err(|e| secret_error(&e))?
            .ok_or_else(|| {
                AppError::Calendar(
                    "Google Calendar is not connected; run `sentri calendar auth connect`".into(),
                )
            })?;
        let (client, _) = self.google_client()?;
        let tokens = oauth::refresh(
            self.google.http()?,
            &self.google.endpoints,
            &client,
            &Secret::new(refresh.expose()),
            now,
        )
        .await?;
        self.google
            .remember(Some((tokens.access.clone(), tokens.expires_at)));
        Ok(tokens.access)
    }

    /// Reads changes from Google. Failures are recorded (with a retry time)
    /// and never remove local entries.
    pub async fn sync_google(&self, trigger: SyncTrigger) -> Result<GoogleSyncReport, AppError> {
        let lock = Arc::clone(&self.google.sync_lock);
        let _running = if trigger == SyncTrigger::Auto {
            // An automatic sync never waits behind another one.
            match lock.try_lock_owned() {
                Ok(guard) => guard,
                Err(_) => {
                    return Ok(GoogleSyncReport {
                        not_run: Some("another sync is running".into()),
                        ..GoogleSyncReport::default()
                    });
                }
            }
        } else {
            lock.lock_owned().await
        };
        let calendar_id = self.calendar_id();
        let now = Utc::now();
        if trigger == SyncTrigger::Auto {
            let status = self.google_status().await?;
            let reason = match (&status.connection, status.next_auto) {
                (Connection::Connected, Some(next)) if next > now => Some("not due yet".to_owned()),
                (Connection::Connected, Some(_)) => None,
                (Connection::Connected, None) => Some("automatic sync is off".to_owned()),
                (Connection::NotConnected, _) => Some("not connected".to_owned()),
                (Connection::Unknown(why), _) => Some(why.clone()),
            };
            if let Some(reason) = reason {
                return Ok(GoogleSyncReport {
                    not_run: Some(reason),
                    ..GoogleSyncReport::default()
                });
            }
        }
        match self
            .run_google_sync(&calendar_id, trigger == SyncTrigger::Manual)
            .await
        {
            Ok(report) => Ok(report),
            Err(e) => {
                let state = self.store().calendar_sync(&calendar_id).await?;
                let retry = match &e {
                    AppError::Google(GoogleError::RateLimited {
                        retry_after: Some(after),
                    }) => {
                        Duration::from_std(*after).unwrap_or_else(|_| backoff(state.failures + 1))
                    }
                    _ => backoff(state.failures + 1),
                };
                self.store()
                    .save_calendar_failed(
                        &calendar_id,
                        &e.to_string(),
                        Some(now + retry),
                        false,
                        now,
                    )
                    .await?;
                Err(e)
            }
        }
    }

    fn sync_window(&self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let c = &self.config().calendar;
        (
            now - Duration::days(i64::from(c.sync_past_days)),
            now + Duration::days(i64::from(c.sync_future_days)),
        )
    }

    async fn run_google_sync(
        &self,
        calendar_id: &str,
        interactive: bool,
    ) -> Result<GoogleSyncReport, AppError> {
        let now = Utc::now();
        let api = self.calendar_api()?;
        let state = self.store().calendar_sync(calendar_id).await?;
        let mut token = self.access_token(interactive).await?;
        let window = self.sync_window(now);
        let full_listing = Listing::Window {
            time_min: window.0,
            time_max: window.1,
        };
        let mut listing = state
            .sync_token
            .clone()
            .map_or_else(|| full_listing.clone(), Listing::Since);
        let mut report = GoogleSyncReport {
            full: state.sync_token.is_none(),
            ..GoogleSyncReport::default()
        };
        let mut seen = HashSet::new();
        let mut page_token: Option<String> = None;
        let (mut restarted, mut reauthorized) = (false, false);
        loop {
            match api
                .list(&token, calendar_id, &listing, page_token.as_deref())
                .await
            {
                Ok(page) => {
                    report.pages += 1;
                    report.skipped += page.skipped;
                    if report.full {
                        seen.extend(page.events.iter().map(|e| e.id.clone()));
                    }
                    report
                        .applied
                        .add(self.store().apply_remote_events(&page.events, now).await?);
                    if let Some(next) = page.next_page_token {
                        if report.pages >= MAX_PAGES {
                            return Err(AppError::Calendar(
                                "Google kept sending pages; stopped to be safe".into(),
                            ));
                        }
                        page_token = Some(next);
                        continue;
                    }
                    if report.full {
                        report.applied.add(
                            self.store()
                                .sweep_missing_events(calendar_id, &seen, window, now)
                                .await?,
                        );
                    }
                    self.store()
                        .save_calendar_synced(
                            calendar_id,
                            page.next_sync_token.as_deref(),
                            report.full.then_some(window),
                            now,
                        )
                        .await?;
                    return Ok(report);
                }
                // The sync token expired: read the whole window again.
                Err(GoogleError::Gone) if !restarted && !report.full => {
                    restarted = true;
                    self.store()
                        .save_calendar_failed(calendar_id, "full sync required", None, true, now)
                        .await?;
                    listing = full_listing.clone();
                    page_token = None;
                    report.full = true;
                }
                Err(GoogleError::Unauthorized) if !reauthorized => {
                    reauthorized = true;
                    self.google.remember(None);
                    token = self.access_token(interactive).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }

    /// Sends an entry to Google: creates it, or sends the changes made
    /// here. Call it only after you confirmed. Safe to repeat: an
    /// interrupted publish reuses the same event id.
    pub async fn publish_entry(&self, id: i64) -> Result<(CalendarEntry, Published), AppError> {
        let entry = self.store().calendar_entry(id).await?;
        if entry.read_only() {
            return Err(AppError::Calendar(
                "this event is organized by someone else; change it in Google Calendar".into(),
            ));
        }
        match entry.sync_state {
            SyncState::Synced => Ok((entry, Published::AlreadySynced)),
            SyncState::Conflict => Err(AppError::Calendar(
                "this entry changed here and in Google; resolve the conflict first".into(),
            )),
            SyncState::Modified => self.send_update(entry).await,
            SyncState::RemoteDeleted => {
                // Deleted in Google: publish again as a new event.
                let entry = self.store().unlink_entry(id, Utc::now()).await?;
                self.send_new(entry, &Utc::now().timestamp().to_string())
                    .await
            }
            SyncState::Local => self.send_new(entry, "").await,
        }
    }

    async fn send_new(
        &self,
        entry: CalendarEntry,
        generation: &str,
    ) -> Result<(CalendarEntry, Published), AppError> {
        let now = Utc::now();
        let installation = self
            .store()
            .meta_or_insert("installation_id", &oauth::new_state()?)
            .await?;
        let seed = if generation.is_empty() {
            installation
        } else {
            format!("{installation}:{generation}")
        };
        let calendar_id = self.calendar_id();
        let entry = self
            .store()
            .reserve_google_event(entry.id, &calendar_id, &google_event_id(&seed, entry.id))
            .await?;
        let link = entry
            .google
            .clone()
            .ok_or_else(|| AppError::Calendar("could not reserve a Google event id".into()))?;
        let zone = self.default_zone()?;
        let source = match entry.opportunity_id {
            Some(opp) => self
                .store()
                .get(sentri_core::OpportunityId(opp))
                .await
                .ok()
                .and_then(|item| Url::parse(item.opportunity.original_url.as_str()).ok()),
            None => None,
        };
        let api = self.calendar_api()?;
        let token = self.access_token(true).await?;
        let fields = outgoing(&entry, &zone);
        let inserted = api
            .insert(
                &token,
                &link.calendar_id,
                &link.event_id,
                &fields,
                &zone,
                source.as_ref().map(|u| ("SENTRI", u)),
            )
            .await;
        let remote = match inserted {
            Ok(remote) => remote,
            // An earlier attempt reached Google: it is our event.
            Err(GoogleError::Duplicate) => {
                let existing = api.get(&token, &link.calendar_id, &link.event_id).await?;
                if existing.cancelled {
                    return Err(AppError::Calendar(
                        "this event was deleted in Google; publish again to create a new one"
                            .into(),
                    ));
                }
                if existing.fields == fields {
                    existing
                } else {
                    api.update(
                        &token,
                        &link.calendar_id,
                        &link.event_id,
                        existing.etag.as_deref(),
                        &fields,
                        &zone,
                    )
                    .await?
                }
            }
            Err(e) => return Err(e.into()),
        };
        let entry = self.store().mark_published(entry.id, &remote, now).await?;
        Ok((entry, Published::Created))
    }

    async fn send_update(
        &self,
        entry: CalendarEntry,
    ) -> Result<(CalendarEntry, Published), AppError> {
        let link = entry
            .google
            .clone()
            .ok_or_else(|| AppError::Calendar("this entry is not linked to Google".into()))?;
        let zone = self.default_zone()?;
        let api = self.calendar_api()?;
        let token = self.access_token(true).await?;
        let updated = api
            .update(
                &token,
                &link.calendar_id,
                &link.event_id,
                link.etag.as_deref(),
                &outgoing(&entry, &zone),
                &zone,
            )
            .await;
        match updated {
            Ok(remote) => {
                let entry = self
                    .store()
                    .mark_published(entry.id, &remote, Utc::now())
                    .await?;
                Ok((entry, Published::Updated))
            }
            Err(GoogleError::PreconditionFailed) => {
                let remote = api.get(&token, &link.calendar_id, &link.event_id).await?;
                self.store()
                    .apply_remote_events(&[remote], Utc::now())
                    .await?;
                Err(AppError::Calendar(
                    "the event changed in Google meanwhile; nothing was sent — review the conflict"
                        .into(),
                ))
            }
            Err(GoogleError::NotFound | GoogleError::Gone) => {
                self.record_remote_deletion(&link.calendar_id, &link.event_id)
                    .await?;
                Err(AppError::Calendar(
                    "the event was deleted in Google; your version is kept here".into(),
                ))
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn record_remote_deletion(
        &self,
        calendar_id: &str,
        event_id: &str,
    ) -> Result<(), AppError> {
        let gone = RemoteEvent {
            calendar_id: calendar_id.to_owned(),
            id: event_id.to_owned(),
            cancelled: true,
            status: Some("cancelled".into()),
            fields: sentri_core::calendar::EventFields::default(),
            etag: None,
            updated: None,
            html_link: None,
            recurring_event_id: None,
            editable: true,
        };
        self.store()
            .apply_remote_events(&[gone], Utc::now())
            .await?;
        Ok(())
    }

    /// Deletes the event in Google Calendar, then here. Call it only after
    /// a confirmation that says it deletes from Google. It refuses when the
    /// event changed in Google since SENTRI read it.
    pub async fn delete_entry_in_google(&self, id: i64) -> Result<(), AppError> {
        let entry = self.store().calendar_entry(id).await?;
        let link = entry
            .google
            .clone()
            .filter(|_| entry.in_google())
            .ok_or_else(|| AppError::Calendar("this entry is not in Google Calendar".into()))?;
        if entry.read_only() {
            return Err(AppError::Calendar(
                "this event is organized by someone else; SENTRI does not delete it".into(),
            ));
        }
        if entry.sync_state == SyncState::Conflict {
            return Err(AppError::Calendar(
                "this entry is in conflict; resolve it before deleting".into(),
            ));
        }
        let api = self.calendar_api()?;
        let token = self.access_token(true).await?;
        match api
            .delete(
                &token,
                &link.calendar_id,
                &link.event_id,
                link.etag.as_deref(),
            )
            .await
        {
            Ok(()) | Err(GoogleError::NotFound) => {
                self.store().purge_entry(id).await?;
                Ok(())
            }
            Err(GoogleError::PreconditionFailed) => {
                let remote = api.get(&token, &link.calendar_id, &link.event_id).await?;
                self.store()
                    .apply_remote_events(&[remote], Utc::now())
                    .await?;
                Err(AppError::Calendar(
                    "the event changed in Google since SENTRI read it; nothing was deleted".into(),
                ))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The Google version kept for an entry in conflict.
    pub async fn entry_conflict(&self, id: i64) -> Result<Option<EntryConflict>, AppError> {
        Ok(self.store().entry_conflict(id).await?)
    }

    /// Settles a conflict here: the `from_google` fields take Google's
    /// value, the others keep yours. Nothing is sent; publish afterwards
    /// (with confirmation) if the result differs from Google's.
    pub async fn resolve_conflict(
        &self,
        id: i64,
        from_google: &[Field],
    ) -> Result<CalendarEntry, AppError> {
        let entry = self.store().calendar_entry(id).await?;
        let conflict = self
            .store()
            .entry_conflict(id)
            .await?
            .ok_or_else(|| AppError::Calendar("this entry has no conflict".into()))?;
        let chosen = entry.fields().take(&conflict.remote, from_google);
        Ok(self
            .store()
            .resolve_conflict(id, &chosen, Utc::now())
            .await?)
    }

    /// Keeps an entry only in SENTRI, without its link to Google. Nothing
    /// changes in Google.
    pub async fn keep_only_here(&self, id: i64) -> Result<CalendarEntry, AppError> {
        Ok(self.store().unlink_entry(id, Utc::now()).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_is_capped() {
        assert_eq!(backoff(1), Duration::minutes(2));
        assert_eq!(backoff(3), Duration::minutes(8));
        assert_eq!(backoff(50), Duration::hours(6));
    }
}
