//! Terminal lifecycle and the event loop.
//!
//! Terminal events are read on a dedicated thread; effects run as tokio tasks
//! and report back through a channel, so the UI never blocks on the network.

use std::io::stdout;
use std::time::Duration;

use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use sentri_app::{Published, Sentri, SyncTrigger};
use sentri_core::{Action, FeedQuery};
use tokio::sync::mpsc::{self, UnboundedSender};

use crate::state::{Effect, Msg, Overview, ProfileState, State};
use crate::theme::{Palette, Theme};
use crate::ui;

/// Errors that end the TUI.
#[derive(Debug, thiserror::Error)]
pub enum TuiError {
    #[error("terminal error: {0}")]
    Io(#[from] std::io::Error),
}

/// Opens the TUI and runs until the user quits.
pub async fn run(app: Sentri, config_path: String) -> Result<(), TuiError> {
    let mut terminal = ratatui::init();
    // Mouse capture is best effort: some terminals do not support it.
    let mouse = execute!(stdout(), EnableMouseCapture).is_ok();
    let result = event_loop(&mut terminal, app, config_path).await;
    if mouse {
        let _ = execute!(stdout(), DisableMouseCapture);
    }
    ratatui::restore();
    result
}

async fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    app: Sentri,
    config_path: String,
) -> Result<(), TuiError> {
    let ui = &app.config().ui;
    let palette = match ui.colors {
        sentri_app::ColorMode::Auto => Palette::detect(),
        sentri_app::ColorMode::Truecolor => Palette::TRUECOLOR,
        sentri_app::ColorMode::Indexed => Palette::INDEXED,
    };
    let theme = Theme::new(palette);
    // Ask about graphics before the reader thread starts consuming stdin.
    let graphics = crate::graphics::Graphics::detect(ui.images);
    let (event_tx, mut events) = mpsc::unbounded_channel();
    spawn_terminal_reader(event_tx);
    let (msg_tx, mut msgs) = mpsc::unbounded_channel();

    let mut state = State {
        loading: true,
        density: crate::state::Density::from_name(&ui.density).unwrap_or_default(),
        ui: crate::state::UiPrefs::from_config(ui, palette == Palette::INDEXED),
        cards: crate::state::presentation::CardPrefs::from_config(&app.config().cards),
        dashboard: crate::state::presentation::DashboardPrefs::from_config(&app.config().dashboard),
        keymap: crate::state::keymap(&app.config().keys),
        graphics,
        calendar: crate::state::calendar::CalendarState {
            view: crate::state::calendar::CalView::from_name(&app.config().calendar.default_view),
            sunday_first: app.config().calendar.week_start == "sunday",
            ..crate::state::calendar::CalendarState::default()
        },
        ..State::default()
    };
    state.startup = Some(startup_screen(
        &app,
        &state,
        palette,
        std::path::Path::new(&config_path),
    ));
    if app.config().needs_onboarding() {
        state.onboarding = Some(crate::state::onboarding::Onboarding::from_config(
            &app.config(),
            sentri_app::timezone::detect(),
        ));
    }
    state.announce_graphics();
    // One small SQLite read, before the first feed load asks for them.
    if let Some(saved) = app.saved_feed_filters().await {
        state.restore_filters(saved);
    }
    let (done_tx, mut done) = mpsc::unbounded_channel();
    let mut loads = Loads::new(app.clone(), config_path.clone(), done_tx);
    loads.request(&state, &Effect::Load);
    execute(&app, Effect::LoadProfile, &config_path, &msg_tx);
    spawn_auto_sync(app.clone(), msg_tx.clone());

    let mut frames: u64 = 0;
    while !state.quit {
        // Checked before drawing: a splash frame on screen always gets one
        // more wake-up (see `State::wake_interval`).
        let splash = state.splash_visible();
        let drawn = std::time::Instant::now();
        terminal.draw(|frame| ui::draw(frame, &mut state, &theme))?;
        frames += 1;
        if frames == 1 {
            tracing::debug!(target: "sentri::perf", "first frame");
        }
        tracing::trace!(target: "sentri::perf", frame = frames, us = drawn.elapsed().as_micros(), "draw");
        let timer = state.wake_interval(splash);
        let effects = tokio::select! {
            () = wait(timer) => {
                state.on_timer();
                Vec::new()
            }
            Some(event) = events.recv() => match event {
                Event::Key(key) if key.kind == KeyEventKind::Press => state.on_key(key),
                Event::Mouse(mouse) => state.on_mouse(mouse),
                _ => Vec::new(), // resize: just redraw
            },
            Some(msg) = msgs.recv() => state.on_msg(msg),
            Some(finished) = done.recv() => match loads.finish(&state, finished) {
                Some(msg) => state.on_msg(msg),
                None => Vec::new(),
            },
            else => break,
        };
        let pending = state.pending();
        for effect in effects.into_iter().chain(pending) {
            if !loads.request(&state, &effect) {
                execute(&app, effect, &config_path, &msg_tx);
            }
        }
    }
    Ok(())
}

/// A feed or overview load that ended, with the message it produced.
#[derive(Debug)]
enum Finished {
    Feed(Msg),
    Overview(Msg),
}

/// One kind of load: whether it runs, and whether it was asked for again
/// meanwhile.
#[derive(Debug, Default)]
struct Slot {
    running: bool,
    again: bool,
}

impl Slot {
    /// Whether to start now; otherwise it starts again when the running
    /// one ends.
    fn request(&mut self) -> bool {
        if self.running {
            self.again = true;
            false
        } else {
            self.running = true;
            true
        }
    }

    /// The running load ended; whether it must run again.
    fn finish(&mut self) -> bool {
        self.running = false;
        std::mem::take(&mut self.again)
    }
}

/// Feed and overview loads. Each reads many rows, so at most one of each
/// runs at a time and requests made meanwhile collapse into one more run:
/// fast section switches never stack full loads, and a result made stale
/// by a newer request is dropped instead of replacing it.
#[derive(Debug)]
struct Loads {
    app: Sentri,
    config_path: String,
    tx: UnboundedSender<Finished>,
    feed: Slot,
    overview: Slot,
}

impl Loads {
    fn new(app: Sentri, config_path: String, tx: UnboundedSender<Finished>) -> Self {
        Self {
            app,
            config_path,
            tx,
            feed: Slot::default(),
            overview: Slot::default(),
        }
    }

    /// Handles the effects that load the feed or the overview; `false` for
    /// any other effect.
    fn request(&mut self, state: &State, effect: &Effect) -> bool {
        let (feed, overview) = match effect {
            Effect::Load => (true, true),
            Effect::LoadFeed => (true, false),
            Effect::RefreshOverview => (false, true),
            _ => return false,
        };
        if feed && self.feed.request() {
            self.start_feed(state);
        }
        if overview && self.overview.request() {
            self.start_overview();
        }
        true
    }

    /// Records a finished load. Returns its message, unless a newer feed
    /// request made it stale (that request starts now instead).
    fn finish(&mut self, state: &State, finished: Finished) -> Option<Msg> {
        match finished {
            Finished::Feed(msg) => {
                if self.feed.finish() && self.feed.request() {
                    self.start_feed(state);
                    return None;
                }
                Some(msg)
            }
            Finished::Overview(msg) => {
                if self.overview.finish() && self.overview.request() {
                    self.start_overview();
                }
                Some(msg)
            }
        }
    }

    fn start_feed(&self, state: &State) {
        let query = state.effective_query();
        let remember = state.filters_to_remember();
        let app = self.app.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let _ = tx.send(Finished::Feed(load(&app, &query).await));
            // Writes only when the filters changed.
            if let Err(error) = app.save_feed_filters(&remember).await {
                tracing::debug!(%error, "could not remember the feed filters");
            }
        });
    }

    fn start_overview(&self) {
        let app = self.app.clone();
        let tx = self.tx.clone();
        let config_path = self.config_path.clone();
        tokio::spawn(async move {
            let _ = tx.send(Finished::Overview(overview(&app, config_path).await));
        });
    }
}

/// Sleeps for `timer`, or forever when there is none.
async fn wait(timer: Option<Duration>) {
    match timer {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending().await,
    }
}

/// The Observer awakening, with the steps that already finished before the
/// event loop starts (theme and terminal detection run synchronously).
fn startup_screen(
    app: &Sentri,
    state: &State,
    palette: Palette,
    config_path: &std::path::Path,
) -> crate::state::startup::Startup {
    use crate::observer::SplashEnv;
    use crate::state::startup::{Context, Level, Pace, Startup, Status, Step};
    let env = SplashEnv::detect();
    let config = app.config();
    let mode = env.mode(config.onboarding.startup_animation);
    let now = std::time::Instant::now();
    let mut startup = Startup::new(mode, env.unicode(config.ui.ascii_icons), now);
    startup.context = Context::from_config(&config.profile, &config.discovery);
    startup.context.first_run = config.needs_onboarding();
    startup.pace = Pace::from_name(&config.onboarding.startup_style);
    let colors = if palette == Palette::INDEXED {
        "256 colors"
    } else {
        "truecolor"
    };
    startup.resolve(
        Step::Observer,
        Status::Done(format!("Gruvbox Dark · {colors}")),
        now,
    );
    let d = state.graphics.diagnosis();
    let mut environment = format!(
        "{} · images: {}",
        d.emulator.name(),
        state.graphics.renderer(config.ui.images).label()
    );
    if d.tmux.is_some() {
        environment.push_str(" · tmux");
    }
    startup.resolve(Step::Environment, Status::Done(environment), now);
    // The configuration was read before the interface started.
    let mut loaded = home_relative(config_path);
    if !config_path.exists() {
        loaded.push_str(" · built-in defaults");
    }
    if startup.context.first_run {
        loaded.push_str(" · first run");
    }
    startup.resolve(Step::Configuration, Status::Done(loaded), now);
    if let Some(place) = startup.context.location.clone() {
        startup.log(now, Level::Info, "profile", format!("location {place}"));
    }
    let scopes = if startup.context.scopes.is_empty() {
        "no location bonus".to_owned()
    } else {
        startup.context.scopes.join(" · ")
    };
    startup.log(now, Level::Info, "discovery", scopes);
    startup
}

/// `path` with the home directory shown as `~`.
fn home_relative(path: &std::path::Path) -> String {
    std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .and_then(|home| {
            path.strip_prefix(home)
                .ok()
                .map(|rest| format!("~/{}", rest.display()))
        })
        .unwrap_or_else(|| path.display().to_string())
}

/// Reads Google Calendar changes in the background when due
/// (`[calendar] auto_sync_minutes`). It starts after the first screen,
/// never blocks drawing, and only reads: nothing is sent to Google.
fn spawn_auto_sync(app: Sentri, tx: UnboundedSender<Msg>) {
    if app.config().calendar.auto_sync_minutes == 0 {
        return;
    }
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        loop {
            // The app decides whether a sync is due (interval, backoff,
            // connection); most ticks do nothing.
            let msg = match app.sync_google(SyncTrigger::Auto).await {
                Ok(report) if report.not_run.is_some() => None,
                Ok(report) => Some(Msg::AutoSynced(report.applied.changed() > 0)),
                // Already recorded with a retry time; the footer shows it.
                Err(_) => Some(Msg::AutoSynced(false)),
            };
            if let Some(msg) = msg
                && tx.send(msg).is_err()
            {
                return;
            }
            if tx.is_closed() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
}

fn spawn_terminal_reader(tx: UnboundedSender<Event>) {
    std::thread::spawn(move || {
        loop {
            match event::poll(Duration::from_millis(250)) {
                Ok(true) => match event::read() {
                    Ok(ev) => {
                        if tx.send(ev).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                },
                Ok(false) => {
                    if tx.is_closed() {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    });
}

/// Pause after the last keystroke (search) or toggle (filter panel) before
/// the feed reloads: fast typing costs one query, and the pause stays under
/// what feels instant.
const DEBOUNCE: Duration = Duration::from_millis(120);

/// Sources fetched at the same time. Most live on different hosts; the few
/// that share one (Google News, Get on Board) stay well under rate limits.
const COLLECT_PARALLELISM: usize = 4;

/// Runs an effect in the background and reports the result as a [`Msg`].
fn execute(app: &Sentri, effect: Effect, config_path: &str, tx: &UnboundedSender<Msg>) {
    let app = app.clone();
    let tx = tx.clone();
    match effect {
        // Feed and overview loads go through `Loads`.
        Effect::Load | Effect::LoadFeed | Effect::RefreshOverview => {}
        Effect::Debounce(generation) => {
            tokio::spawn(async move {
                tokio::time::sleep(DEBOUNCE).await;
                let _ = tx.send(Msg::Debounced(generation));
            });
        }
        Effect::Act(id, action) => {
            tokio::spawn(async move {
                let msg = match app.act(id, action).await {
                    Ok(new_state) => Msg::Acted(id, new_state),
                    Err(e) => Msg::Failed(format!("Could not update #{id}: {e}")),
                };
                let _ = tx.send(msg);
                if !matches!(action, Action::Viewed) {
                    let _ = tx.send(Msg::Info(describe(action)));
                }
            });
        }
        Effect::AddLink(url) => {
            tokio::spawn(async move {
                let msg = match app
                    .add_link(&url, &sentri_app::LinkOverrides::default())
                    .await
                {
                    Ok(outcome) => Msg::Added(Box::new(outcome)),
                    Err(e) => Msg::Failed(format!("Could not add link: {e}")),
                };
                let _ = tx.send(msg);
            });
        }
        Effect::Collect => execute_collect(app, tx),
        Effect::LoadProfile => load_profile(app, tx),
        github @ (Effect::LoadGitHub
        | Effect::AutoSyncGitHub
        | Effect::SyncGitHub
        | Effect::SetGitHubExclusion(..)) => {
            execute_github(app, &github, tx);
        }
        oss @ (Effect::LoadOpenSource
        | Effect::AutoSyncOpenSource
        | Effect::SyncOpenSource(_)
        | Effect::SaveOpenSource(_)) => execute_open_source(app, oss, tx),
        source @ (Effect::SaveSource { .. }
        | Effect::DeleteSource(_)
        | Effect::ToggleSource(..)
        | Effect::RefreshSource(_)) => execute_source(app, config_path, source, tx),
        settings @ (Effect::SaveSettings(_) | Effect::RestoreDefaults) => {
            let msg = execute_settings(config_path, settings);
            if let Msg::SettingsSaved(saved) = &msg {
                // Profile, scoring and sources apply immediately.
                app.reload_config(saved.config.clone());
                load_profile(app.clone(), tx.clone());
            }
            let _ = tx.send(msg);
        }
        history @ (Effect::LoadActivity | Effect::LoadDay(_)) => execute_history(app, &history, tx),
        calendar @ (Effect::LoadDraft(_)
        | Effect::SaveEntry { .. }
        | Effect::LoadCalendar(..)
        | Effect::CreateEntry(_)
        | Effect::DeleteEntry(_)
        | Effect::LoadGoogleStatus
        | Effect::SyncCalendar
        | Effect::PublishEntry(_)
        | Effect::DeleteInGoogle(_)
        | Effect::UnlinkEntry(_)
        | Effect::LoadConflict(_)
        | Effect::ResolveConflict(..)) => execute_calendar(app, calendar, tx),
        detail @ (Effect::LoadDetail(_)
        | Effect::LoadImage(_)
        | Effect::OpenEditor(_)
        | Effect::SaveEdit { .. }) => execute_detail(app, detail, tx),
        Effect::OpenUrl(url) => {
            let _ = tx.send(open_url(&url));
        }
        onboarding @ (Effect::SaveOnboarding { .. }
        | Effect::CheckGitHub(_)
        | Effect::RestartOnboarding) => execute_onboarding(app, config_path, onboarding, tx),
    }
}

/// Onboarding writes go through the same validated settings writer as
/// Settings; the GitHub check runs in the background.
fn execute_onboarding(app: Sentri, config_path: &str, effect: Effect, tx: UnboundedSender<Msg>) {
    let path = std::path::PathBuf::from(config_path);
    match effect {
        Effect::SaveOnboarding {
            changes,
            backup,
            finish,
        } => {
            let msg = match sentri_app::settings::save_with(&path, &changes, backup) {
                Ok(saved) => {
                    app.reload_config(saved.config.clone());
                    Msg::OnboardingSaved(Box::new(saved), finish)
                }
                Err(e) => Msg::OnboardingFailed(format!("Setup not saved: {e}")),
            };
            let _ = tx.send(msg);
        }
        Effect::CheckGitHub(name) => {
            tokio::spawn(async move {
                let lookup = app.lookup_github(&name).await;
                let _ = tx.send(Msg::GitHubChecked(name, lookup));
            });
        }
        Effect::RestartOnboarding => {
            let msg = match sentri_app::settings::restart_onboarding(&path) {
                Ok(saved) => {
                    app.reload_config(saved.config.clone());
                    Msg::OnboardingRestarted(Box::new(saved), sentri_app::timezone::detect())
                }
                Err(e) => Msg::Failed(format!("Could not restart setup: {e}")),
            };
            let _ = tx.send(msg);
        }
        _ => {}
    }
}

/// Collects every enabled source in parallel, reporting each as it ends.
fn execute_collect(app: Sentri, tx: UnboundedSender<Msg>) {
    tokio::spawn(async move {
        let enabled = app.config().sources.iter().filter(|s| s.enabled).count();
        let _ = tx.send(Msg::CollectStarted(enabled));
        let mut new = 0;
        let mut failed = Vec::new();
        let progress = tx.clone();
        let total = app
            .collect_each(COLLECT_PARALLELISM, |report| {
                match &report.result {
                    Ok((_, n)) => new += n,
                    Err(_) => failed.push(report.source.clone()),
                }
                let _ = progress.send(Msg::SourceCollected(report));
            })
            .await;
        let mut text = format!("Collected from {total} sources: {new} new");
        if !failed.is_empty() {
            failed.sort();
            text.push_str(" · failed: ");
            text.push_str(&failed.join(", "));
        }
        let _ = tx.send(Msg::Collected(text));
    });
}

/// Source management: test, save (with backup), toggle, delete, refresh.
fn execute_source(app: Sentri, config_path: &str, effect: Effect, tx: UnboundedSender<Msg>) {
    let path = std::path::PathBuf::from(config_path);
    tokio::spawn(async move {
        use sentri_app::settings;
        let saved = match effect {
            Effect::SaveSource { original, draft } => {
                let test = match sentri_app::draft_config(&draft) {
                    Ok(config) => app.test_source(&config).await,
                    Err(e) => Err(e),
                };
                let result = match &original {
                    Some(name) => settings::update_source(&path, name, &draft),
                    None => settings::add_source(&path, &draft),
                };
                result.map(|saved| {
                    let note = match test {
                        Ok(n) => format!("Saved {} · test found {n} item(s)", draft.name),
                        Err(e) => format!("Saved {} · warning: test failed: {e}", draft.name),
                    };
                    (saved, note)
                })
            }
            Effect::DeleteSource(name) => settings::remove_source(&path, &name).map(|saved| {
                let store = app.store().clone();
                let forget = name.clone();
                tokio::spawn(async move { store.forget_source(&forget).await });
                (
                    saved,
                    format!("Deleted {name} (its items stay in your feed)"),
                )
            }),
            Effect::ToggleSource(name, enabled) => {
                let key = format!("sources.{name}.enabled");
                settings::save(&path, &[(key, enabled.to_string())]).map(|saved| {
                    let verb = if enabled { "Enabled" } else { "Disabled" };
                    (saved, format!("{verb} {name}"))
                })
            }
            Effect::RefreshSource(name) => {
                let reports = app.collect(Some(&name)).await;
                let text = reports.first().map_or_else(
                    || format!("{name}: not found"),
                    |r| match (&r.result, &r.note) {
                        (Ok(_), Some(note)) => format!("{name}: {note}"),
                        (Ok((seen, new)), None) => format!("{name}: {seen} seen, {new} new"),
                        (Err(e), _) => format!("{name} failed: {e}"),
                    },
                );
                let _ = tx.send(Msg::Collected(text));
                return;
            }
            _ => return,
        };
        let msg = match saved {
            Ok((saved, note)) => {
                app.reload_config(saved.config.clone());
                Msg::SourcesSaved(Box::new(saved), note)
            }
            Err(e) => Msg::Failed(format!("Sources not changed: {e}")),
        };
        let _ = tx.send(msg);
    });
}

/// Writes settings to the configuration file (with a backup).
fn execute_settings(config_path: &str, effect: Effect) -> Msg {
    let path = std::path::PathBuf::from(config_path);
    let result = match effect {
        Effect::SaveSettings(changes) => sentri_app::settings::save(&path, &changes),
        _ => sentri_app::settings::restore_defaults(&path),
    };
    match result {
        Ok(saved) => Msg::SettingsSaved(Box::new(saved)),
        Err(e) => Msg::Failed(format!("Settings not saved: {e}")),
    }
}

/// Loads the GitHub identity shown in the sidebar.
fn load_profile(app: Sentri, tx: UnboundedSender<Msg>) {
    tokio::spawn(async move {
        let profile = match app.github_profile().await {
            Ok(None) => ProfileState::NotConfigured,
            Ok(Some(profile)) => {
                let avatar = app.github_avatar(&profile).await.ok();
                ProfileState::Ready(Box::new(profile), avatar)
            }
            Err(e) => ProfileState::Unavailable(e.to_string()),
        };
        let _ = tx.send(Msg::Profile(profile));
        // Public repository languages refine open-source ranking; the feed
        // reloads only when they actually changed.
        let before = app.cached_github_signals();
        match app.refresh_github_signals().await {
            Ok(Some(after)) if before.as_ref() != Some(&after) => {
                let _ = tx.send(Msg::PersonalizationChanged);
            }
            Ok(_) => {}
            // The error names the user's profile URL; keep it out of logs.
            Err(_) => tracing::debug!("GitHub languages unavailable"),
        }
    });
}

/// GitHub › My Projects: reads SQLite, or syncs in the background. Never
/// blocks the interface; the network is only touched by a sync.
fn execute_github(app: Sentri, effect: &Effect, tx: UnboundedSender<Msg>) {
    let effect = effect.clone();
    tokio::spawn(async move {
        match effect {
            Effect::LoadGitHub => {
                let msg = match app.github_projects().await {
                    Ok(view) => Msg::GitHub(Box::new(view)),
                    Err(e) => Msg::Failed(format!("Could not read GitHub data: {e}")),
                };
                let _ = tx.send(msg);
            }
            Effect::AutoSyncGitHub => {
                let hours = app.config().github.auto_sync_hours;
                let due = app
                    .github_sync_due(chrono::Duration::hours(i64::from(hours)))
                    .await
                    .unwrap_or(false);
                if due {
                    let _ = tx.send(Msg::GitHubSyncing);
                    sync_github(&app, &tx).await;
                }
            }
            Effect::SyncGitHub => sync_github(&app, &tx).await,
            Effect::SetGitHubExclusion(kind, key, exclude) => {
                let what = match kind {
                    sentri_app::ExclusionKind::Repo => "repository",
                    sentri_app::ExclusionKind::Tech => "technology",
                };
                let result = app
                    .set_github_exclusion(kind, &key, exclude)
                    .await
                    .map(|_| {
                        if exclude {
                            format!("Excluded {what} {key} from the analysis and recommendations")
                        } else {
                            format!("{key} counts again in the analysis")
                        }
                    })
                    .map_err(|e| format!("Could not change the exclusion: {e}"));
                let _ = tx.send(Msg::GitHubExcluded(result));
            }
            _ => {}
        }
    });
}

async fn sync_github(app: &Sentri, tx: &UnboundedSender<Msg>) {
    let result = app
        .sync_github(sentri_app::SyncMode::Full)
        .await
        .map(|report| report.summary())
        .map_err(|e| e.to_string());
    let _ = tx.send(Msg::GitHubSynced(result));
}

/// GitHub › Open Source and Contributions: SQLite reads, background syncs
/// (one scope at a time, never during rendering) and local choices.
fn execute_open_source(app: Sentri, effect: Effect, tx: UnboundedSender<Msg>) {
    use crate::state::github_oss::Change;
    use sentri_app::OssScope;
    tokio::spawn(async move {
        match effect {
            Effect::LoadOpenSource => {
                let msg = match app.open_source().await {
                    Ok(view) => Msg::OpenSource(Box::new(view)),
                    Err(e) => Msg::Failed(format!("Could not read Open Source data: {e}")),
                };
                let _ = tx.send(msg);
            }
            Effect::AutoSyncOpenSource => {
                // Stars first: issue search reads the projects they list.
                for scope in [OssScope::Projects, OssScope::Contributions] {
                    if app.open_source_due(scope).await.unwrap_or(false) {
                        let _ = tx.send(Msg::OssSyncing(scope));
                        sync_open_source(&app, scope, &tx).await;
                    }
                }
            }
            Effect::SyncOpenSource(scope) => sync_open_source(&app, scope, &tx).await,
            Effect::SaveOpenSource(change) => {
                let result = match change {
                    Change::Track(repo, track) => {
                        app.track_repo(&repo, track).await.map(|()| match track {
                            Some(sentri_core::github::Track::Following) => {
                                format!("Following {} (GitHub stars unchanged)", repo.full_name)
                            }
                            Some(sentri_core::github::Track::Ignored) => {
                                format!("Ignoring {}", repo.full_name)
                            }
                            None => format!("No longer tracking {}", repo.full_name),
                        })
                    }
                    Change::RepoNote(repo, note) => app
                        .note_repo(&repo, note.as_deref())
                        .await
                        .map(|()| format!("Note saved for {}", repo.full_name)),
                    Change::Mark(id, mark) => app.mark_issue(id, mark).await.map(|()| {
                        match mark {
                            Some(sentri_core::github::Mark::Saved) => "Issue saved",
                            Some(sentri_core::github::Mark::Dismissed) => "Issue dismissed",
                            None => "Issue mark cleared",
                        }
                        .to_owned()
                    }),
                    Change::IssueNote(id, note) => app
                        .note_issue(id, note.as_deref())
                        .await
                        .map(|()| "Note saved".to_owned()),
                };
                let _ = tx.send(Msg::OssSaved(result.map_err(|e| e.to_string())));
            }
            _ => {}
        }
    });
}

async fn sync_open_source(app: &Sentri, scope: sentri_app::OssScope, tx: &UnboundedSender<Msg>) {
    let result = app
        .sync_open_source(scope)
        .await
        .map(|report| report.summary(scope))
        .map_err(|e| e.to_string());
    let _ = tx.send(Msg::OssSynced(scope, result));
}

/// History section loads.
fn execute_history(app: Sentri, effect: &Effect, tx: UnboundedSender<Msg>) {
    match effect {
        Effect::LoadActivity => {
            tokio::spawn(async move {
                let msg = match app.activity(crate::state::history::DAYS).await {
                    Ok(days) => Msg::Activity(days),
                    Err(e) => Msg::Failed(format!("Could not load activity: {e}")),
                };
                let _ = tx.send(msg);
            });
        }
        &Effect::LoadDay(day) => {
            tokio::spawn(async move {
                let msg = match app.day_entries(day).await {
                    Ok(entries) => Msg::DayEntries(day, entries),
                    Err(e) => Msg::Failed(format!("Could not load {day}: {e}")),
                };
                let _ = tx.send(msg);
            });
        }
        _ => {}
    }
}

/// Saves the event form here and, only when you confirmed it, in Google.
/// A failed publish keeps the entry saved here, pending.
async fn save_entry(
    app: &Sentri,
    target: crate::state::calendar_form::Target,
    entry: &sentri_app::NewEntry,
    date_source: sentri_core::calendar::DateSource,
    publish: bool,
) -> Msg {
    use crate::state::calendar_form::Target;
    let saved = match target {
        Target::New => app.create_entry(entry).await,
        Target::Edit(id) => app.update_entry(id, entry).await,
        Target::Opportunity(id) => app.add_opportunity_event(id, entry, date_source).await,
    };
    let saved = match saved {
        Ok(saved) => saved,
        Err(e) => return Msg::Failed(format!("Not saved: {e}")),
    };
    let note = if matches!(target, Target::Opportunity(_)) {
        " (this does not register you)"
    } else {
        ""
    };
    if !publish {
        let pending = if saved.sync_state == sentri_core::calendar::SyncState::Modified {
            " · p sends the changes to Google"
        } else {
            ""
        };
        return Msg::CalendarChanged(format!("Saved \"{}\"{note}{pending}", saved.title));
    }
    match app.publish_entry(saved.id).await {
        Ok(_) => Msg::CalendarChanged(format!(
            "Saved \"{}\" here and in Google Calendar{note}",
            saved.title
        )),
        Err(e) => Msg::CalendarFailed(format!(
            "Saved \"{}\" here; Google Calendar failed ({e}). It stays pending: p retries.",
            saved.title
        )),
    }
}

/// One line about what a Google Calendar sync did.
fn sync_summary(report: &sentri_app::GoogleSyncReport) -> String {
    let a = report.applied;
    let mut parts = vec![format!(
        "Google Calendar synced: {} new, {} updated, {} removed",
        a.inserted, a.updated, a.removed
    )];
    if a.conflicts > 0 {
        parts.push(format!("{} conflict(s): open them to choose", a.conflicts));
    }
    if a.kept_deleted > 0 {
        parts.push(format!("{} deleted in Google kept here", a.kept_deleted));
    }
    parts.join(" · ")
}

/// Calendar effects, in the background. Only the ones you confirmed talk to
/// Google Calendar.
fn execute_calendar(app: Sentri, effect: Effect, tx: UnboundedSender<Msg>) {
    tokio::spawn(async move {
        let msg = match effect {
            Effect::LoadGoogleStatus => match app.google_status().await {
                Ok(status) => Msg::GoogleStatus(Box::new(status)),
                Err(e) => Msg::Failed(format!("Google Calendar state: {e}")),
            },
            Effect::SyncCalendar => match app.sync_google(SyncTrigger::Manual).await {
                Ok(report) => Msg::CalendarChanged(sync_summary(&report)),
                Err(e) => Msg::CalendarFailed(format!(
                    "Google Calendar sync failed: {e}. Your calendar stays available offline."
                )),
            },
            Effect::PublishEntry(id) => match app.publish_entry(id).await {
                Ok((e, Published::Updated)) => {
                    Msg::CalendarChanged(format!("Sent your changes of \"{}\" to Google", e.title))
                }
                Ok((e, _)) => {
                    Msg::CalendarChanged(format!("\"{}\" is in Google Calendar", e.title))
                }
                Err(e) => Msg::CalendarFailed(format!("Not published: {e}")),
            },
            Effect::DeleteInGoogle(id) => match app.delete_entry_in_google(id).await {
                Ok(()) => Msg::CalendarChanged("Deleted in Google Calendar and here".into()),
                Err(e) => Msg::CalendarFailed(format!("Not deleted: {e}")),
            },
            Effect::LoadConflict(id) => {
                match (app.calendar_entry(id).await, app.entry_conflict(id).await) {
                    (Ok(entry), Ok(Some(conflict))) => {
                        Msg::Conflict(Box::new(entry), Box::new(conflict.remote))
                    }
                    (Ok(_), Ok(None)) => Msg::CalendarChanged("No conflict left".into()),
                    (Err(e), _) | (_, Err(e)) => Msg::CalendarFailed(format!("Conflict: {e}")),
                }
            }
            Effect::ResolveConflict(id, fields) => match app.resolve_conflict(id, &fields).await {
                Ok(e) if e.sync_state == sentri_core::calendar::SyncState::Synced => {
                    Msg::CalendarChanged(format!("\"{}\" now matches Google Calendar", e.title))
                }
                Ok(e) => Msg::CalendarChanged(format!(
                    "Resolved here; Google still has its version of \"{}\" — p publishes yours",
                    e.title
                )),
                Err(e) => Msg::CalendarFailed(format!("Not resolved: {e}")),
            },
            Effect::UnlinkEntry(id) => match app.keep_only_here(id).await {
                Ok(e) => Msg::CalendarChanged(format!(
                    "\"{}\" stays only in SENTRI; nothing changed in Google",
                    e.title
                )),
                Err(e) => Msg::CalendarFailed(format!("Could not unlink: {e}")),
            },
            Effect::LoadCalendar(from, to) => match app.calendar(from, to).await {
                Ok(data) => Msg::Calendar(Box::new(data)),
                Err(e) => Msg::Failed(format!("Could not load the calendar: {e}")),
            },
            Effect::LoadDraft(id) => match app.opportunity_draft(id).await {
                Ok(draft) => Msg::Draft(id, Box::new(draft)),
                Err(e) => Msg::Failed(format!("Could not prepare the event: {e}")),
            },
            Effect::SaveEntry {
                target,
                entry,
                date_source,
                publish,
            } => save_entry(&app, target, &entry, date_source, publish).await,
            Effect::CreateEntry(entry) => match app.create_entry(&entry).await {
                Ok(e) => Msg::CalendarChanged(format!("Created \"{}\"", e.title)),
                Err(e) => Msg::Failed(format!("Could not create the entry: {e}")),
            },
            Effect::DeleteEntry(id) => match app.delete_entry(id).await {
                Ok(()) => Msg::CalendarChanged("Entry deleted here".into()),
                Err(e) => Msg::Failed(format!("Could not delete the entry: {e}")),
            },
            _ => return,
        };
        let _ = tx.send(msg);
    });
}

/// Effects behind Details and the editor.
fn execute_detail(app: Sentri, effect: Effect, tx: UnboundedSender<Msg>) {
    match effect {
        Effect::LoadDetail(id) => {
            tokio::spawn(async move {
                let msg = match (
                    app.edit_state(id).await,
                    app.history_for(id, 20).await,
                    app.sightings(id).await,
                ) {
                    (Ok(edit), Ok(history), Ok(sightings)) => {
                        Msg::Detail(Box::new(crate::state::DetailData {
                            id,
                            edit,
                            history,
                            sightings,
                        }))
                    }
                    (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => {
                        Msg::Failed(format!("Could not load #{id}: {e}"))
                    }
                };
                let _ = tx.send(msg);
            });
        }
        Effect::LoadImage(url) => {
            tokio::spawn(async move {
                let thumb = match app.image(&url).await {
                    Ok(thumb) => Some(thumb),
                    Err(error) => {
                        tracing::debug!(%error, "image unavailable");
                        None
                    }
                };
                let _ = tx.send(Msg::Image(url, thumb));
            });
        }
        Effect::OpenEditor(id) => {
            tokio::spawn(async move {
                let msg = match app.edit_state(id).await {
                    Ok(edit) => Msg::EditorReady(id, Box::new(edit)),
                    Err(e) => Msg::Failed(format!("Cannot edit #{id}: {e}")),
                };
                let _ = tx.send(msg);
            });
        }
        Effect::SaveEdit {
            id,
            values,
            reset,
            annotations,
        } => {
            tokio::spawn(async move {
                let msg = match app.save_edit(id, &values, &reset, Some(&annotations)).await {
                    Ok(()) => Msg::Saved(id),
                    Err(e) => Msg::Failed(format!("Could not save #{id}: {e}")),
                };
                let _ = tx.send(msg);
            });
        }
        _ => {}
    }
}

async fn load(app: &Sentri, query: &FeedQuery) -> Msg {
    let started = std::time::Instant::now();
    match app.feed_page(query).await {
        Ok(sentri_app::FeedPage { items, total }) => {
            tracing::debug!(
                target: "sentri::perf",
                items = items.len(),
                ms = started.elapsed().as_millis(),
                "feed loaded"
            );
            Msg::Loaded { items, total }
        }
        Err(e) => Msg::Failed(format!("Could not load the feed: {e}")),
    }
}

async fn overview(app: &Sentri, config_path: String) -> Msg {
    let started = std::time::Instant::now();
    let stats = app.stats().await.unwrap_or_default();
    let insights = app.insights(30).await.unwrap_or_default();
    let news_query = FeedQuery {
        view: sentri_core::FeedView::News,
        sort: sentri_core::SortOrder::Newest,
        limit: Some(12),
        ..FeedQuery::default()
    };
    let news = app.feed(&news_query).await.unwrap_or_default();
    let runs = app.store().latest_runs().await.unwrap_or_default();
    let counts = app
        .view_counts(&crate::state::Section::counted_views())
        .await
        .unwrap_or_default();
    let source_health = app.store().source_states().await.unwrap_or_default();
    // Stored profile only: never fetched from GitHub here.
    let technologies = app
        .match_profile()
        .await
        .ok()
        .flatten()
        .map(|p| p.techs.into_iter().map(|t| t.name).collect())
        .unwrap_or_default();
    tracing::debug!(target: "sentri::perf", ms = started.elapsed().as_millis(), "overview loaded");
    Msg::Overview(Box::new(Overview {
        config: (*app.config()).clone(),
        states: source_health,
        stats,
        insights,
        news,
        counts,
        runs,
        sources: app.config().sources.clone(),
        profile: app.config().profile.clone(),
        config_path,
        database_path: app.config().database_path().display().to_string(),
        technologies,
    }))
}

fn describe(action: Action) -> String {
    match action {
        Action::Set(flag) => format!("Marked as {flag}"),
        Action::Clear(flag) => format!("Removed {flag}"),
        Action::Edited => "Saved changes".into(),
        Action::Scheduled => "Added to calendar".into(),
        Action::Viewed => String::new(),
    }
}

/// Opens a link with `xdg-open` (no shell involved). Over SSH there is no
/// local browser, so the URL is shown instead.
fn open_url(url: &str) -> Msg {
    let graphical =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    let safe = url.starts_with("https://") || url.starts_with("http://");
    if !safe {
        return Msg::Failed("Refusing to open a non-http link".into());
    }
    if !graphical {
        return Msg::Info(format!("No local browser (SSH?). Link: {url}"));
    }
    match std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(mut child) => {
            // Reap the child so it does not linger as a zombie.
            std::thread::spawn(move || child.wait());
            Msg::Info(format!("Opened {url}"))
        }
        Err(e) => Msg::Failed(format!("Could not open the browser ({e}). Link: {url}")),
    }
}

#[cfg(test)]
mod tests {
    use super::Slot;

    #[test]
    fn requests_during_a_load_collapse_into_one_more_run() {
        let mut slot = Slot::default();
        assert!(slot.request(), "starts when idle");
        assert!(!slot.request(), "queued while running");
        assert!(!slot.request(), "still a single queued run");
        assert!(slot.finish(), "the queued request runs next");
        assert!(slot.request());
        assert!(!slot.finish(), "nothing else was asked for");
        assert!(slot.request(), "idle again");
    }
}
