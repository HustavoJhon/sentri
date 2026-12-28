//! `sentri` binary entry point.

mod autoupdate;
mod calendar;
mod clean;
mod cli;
mod doctor;
mod github;
mod locate;
mod output;
mod update;

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use sentri_app::{AddOutcome, Config, LinkOverrides, Sentri, paths};
use sentri_core::{Action, FeedQuery, FeedView, Field, FieldKind, OpportunityId, PriceFilter};
use tracing_subscriber::EnvFilter;

use crate::cli::{AddArgs, Cli, Command, ConfigCommand, FeedArgs, FieldArgs};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config.clone().unwrap_or_else(paths::config_file);
    match cli.command {
        Some(Command::Config(cmd)) => {
            init_logging(LogTarget::Stderr);
            config_command(&cmd, &config_path)
        }
        Some(Command::Terminal) => {
            init_logging(LogTarget::Stderr);
            terminal(&Config::load(&config_path)?);
            Ok(())
        }
        Some(Command::Doctor) => {
            init_logging(LogTarget::Stderr);
            let (text, problems) = doctor::report(&doctor::Facts::gather(&config_path));
            print!("{text}");
            if problems > 0 {
                std::process::exit(1);
            }
            Ok(())
        }
        Some(Command::Update {
            background: true, ..
        }) => {
            init_logging(LogTarget::File(paths::data_dir().join("sentri.log")));
            autoupdate::background(&config_path)
        }
        Some(Command::Clean { check, all }) => {
            init_logging(LogTarget::Stderr);
            clean::run(&config_path, check, all)
        }
        Some(Command::Update { check, no_pull, .. }) => {
            init_logging(LogTarget::Stderr);
            update::run(&config_path, check, !no_pull)
        }
        Some(Command::Onboarding) => {
            init_logging(LogTarget::Stderr);
            let saved = sentri_app::settings::restart_onboarding(&config_path)?;
            println!("Setup will open the next time you run `sentri`.");
            if let Some(backup) = saved.backup {
                println!("Backup: {}", backup.display());
            }
            Ok(())
        }
        Some(Command::Locate { save, city }) => {
            init_logging(LogTarget::Stderr);
            let app = open(&config_path).await?;
            locate::run(&app, &config_path, save, city).await
        }
        Some(Command::Level { level }) => {
            init_logging(LogTarget::Stderr);
            locate::level(&config_path, level)
        }
        Some(Command::Language { language }) => {
            init_logging(LogTarget::Stderr);
            locate::language(&config_path, language)
        }
        Some(command) => {
            init_logging(LogTarget::Stderr);
            let app = open(&config_path).await?;
            run(&app, command).await
        }
        None => {
            use std::io::IsTerminal;
            if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
                anyhow::bail!(
                    "the interface needs an interactive terminal; in scripts use a command \
                     such as `sentri feed` or `sentri collect` (see `sentri --help`)"
                );
            }
            // The interface owns the terminal: logs written to stderr would
            // be drawn over it, so they go to a file next to the database.
            let log = Config::load(&config_path)
                .ok()
                .map(|c| c.database_path().with_file_name("sentri.log"));
            init_logging(log.map_or(LogTarget::Discard, LogTarget::File));
            let app = open(&config_path).await?;
            if app.config().updates.auto {
                autoupdate::start(&config_path);
            }
            let result = sentri_tui::run(app, config_path.display().to_string())
                .await
                .context("TUI failed");
            if let Some(message) = autoupdate::take_message() {
                println!("{message}");
            }
            result
        }
    }
}

/// Where log lines go.
enum LogTarget {
    Stderr,
    /// Appended to a private file (the interface is running).
    File(PathBuf),
    Discard,
}

/// `SENTRI_LOG=debug` raises verbosity.
fn init_logging(target: LogTarget) {
    let filter = EnvFilter::try_from_env("SENTRI_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    match target {
        LogTarget::Stderr => builder.with_writer(std::io::stderr).init(),
        LogTarget::File(path) => match open_log(&path) {
            Ok(file) => builder
                .with_ansi(false)
                .with_writer(std::sync::Mutex::new(file))
                .init(),
            Err(_) => builder.with_writer(std::io::sink).init(),
        },
        LogTarget::Discard => builder.with_writer(std::io::sink).init(),
    }
}

/// Opens the log for appending, readable only by the owner.
fn open_log(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

async fn open(config_path: &std::path::Path) -> Result<Sentri> {
    let config = Config::load(config_path)?;
    Sentri::open(config).await.context("cannot open SENTRI")
}

fn config_command(cmd: &ConfigCommand, path: &std::path::Path) -> Result<()> {
    match cmd {
        ConfigCommand::Init => {
            Config::write_default(path)?;
            println!("Wrote {}", path.display());
        }
        ConfigCommand::Path => println!("{}", path.display()),
        ConfigCommand::Check => {
            let config = Config::load(path)?;
            println!(
                "OK: {} interests, {} sources ({} enabled). Database: {}",
                config.profile.interests.len(),
                config.sources.len(),
                config.sources.iter().filter(|s| s.enabled).count(),
                config.database_path().display()
            );
        }
    }
    Ok(())
}

async fn run(app: &Sentri, command: Command) -> Result<()> {
    match command {
        Command::Add(args) => add(app, args).await?,
        Command::Github(command) => github::run(app, command).await?,
        Command::Edit {
            id,
            fields,
            set,
            reset,
            notes,
            priority,
        } => {
            edit(
                app,
                OpportunityId(id),
                fields,
                &set,
                &reset,
                notes,
                priority,
            )
            .await?;
        }
        Command::Calendar { days, command } => calendar::run(app, days, command).await?,
        Command::Schedule { id } => schedule(app, OpportunityId(id)).await?,
        Command::Sync => calendar::sync(app).await?,
        Command::CalendarDoctor => calendar_doctor(app).await?,
        Command::ReclassifyNews { apply, undo } => reclassify(app, apply, undo).await?,
        Command::Fields => print_fields(),
        Command::Search { words, filters } => {
            let mut query = feed_query(FeedView::All, &filters)?;
            // Words and --search add up.
            let text = [Some(words.join(" ")), filters.search.clone()];
            query.text = Some(text.into_iter().flatten().collect::<Vec<_>>().join(" "));
            print!("{}", output::feed(&app.feed(&query).await?));
        }
        Command::Feed { view, filters } => list(app, view.into(), &filters).await?,
        Command::Saved(f) => list(app, FeedView::Saved, &f).await?,
        Command::Liked(f) => list(app, FeedView::Liked, &f).await?,
        Command::Jobs(f) => list(app, FeedView::Jobs, &f).await?,
        Command::Courses(f) => list(app, FeedView::Courses, &f).await?,
        Command::Events(f) => list(app, FeedView::Events, &f).await?,
        Command::News(f) => list(app, FeedView::News, &f).await?,
        Command::Show { id } => {
            let id = OpportunityId(id);
            app.act(id, Action::Viewed).await?;
            print!("{}", output::details(&app.explain(id).await?));
        }
        Command::Like { id } => toggle(app, id, sentri_core::Flag::Liked).await?,
        Command::Save { id } => toggle(app, id, sentri_core::Flag::Saved).await?,
        Command::Dismiss { id } => toggle(app, id, sentri_core::Flag::Dismissed).await?,
        Command::Mark { id, flag } => {
            app.act(OpportunityId(id), Action::Set(flag.into())).await?;
            println!("#{id}: {} set", sentri_core::Flag::from(flag));
        }
        Command::Unmark { id, flag } => {
            app.act(OpportunityId(id), Action::Clear(flag.into()))
                .await?;
            println!("#{id}: {} cleared", sentri_core::Flag::from(flag));
        }
        Command::History { limit } => {
            for entry in app.history(limit).await? {
                println!(
                    "{}  {:<16}  #{} {}",
                    entry.at.format("%Y-%m-%d %H:%M"),
                    entry.action.as_db(),
                    entry.opportunity_id,
                    entry.title
                );
            }
        }
        Command::Status => status(app).await?,
        Command::Collect { source } => collect(app, source.as_deref()).await?,
        Command::Sources => sources(app).await?,
        Command::Daemon { interval } => {
            let minutes = interval.unwrap_or(app.config().daemon.interval_minutes);
            app.run_daemon(Duration::from_secs(minutes * 60), shutdown_signal())
                .await?;
        }
        Command::Backup { target } => backup(app, target).await?,
        Command::Config(_)
        | Command::Terminal
        | Command::Onboarding
        | Command::Locate { .. }
        | Command::Level { .. }
        | Command::Language { .. }
        | Command::Doctor
        | Command::Clean { .. }
        | Command::Update { .. } => {
            unreachable!("handled before opening the database")
        }
    }
    Ok(())
}

/// The fields `edit` accepts, with the values each one takes.
fn print_fields() {
    for field in Field::ALL {
        let kind = match field.kind() {
            FieldKind::Choice(options) => options.join("|"),
            other => format!("{other:?}").to_lowercase(),
        };
        println!("{:<16} {:<16} {kind}", field.as_str(), field.label());
    }
}

fn overrides(fields: FieldArgs) -> LinkOverrides {
    LinkOverrides {
        title: fields.title,
        summary: fields.summary,
        category: fields.category,
        modality: fields.modality,
        location: fields.location,
        starts_at: fields.starts,
        deadline: fields.deadline,
        tags: fields.tags,
    }
}

async fn add(app: &Sentri, args: AddArgs) -> Result<()> {
    match app.add_link(&args.url, &overrides(args.fields)).await? {
        AddOutcome::Added { item, warnings } => {
            println!("Added #{}: {}", item.id, item.opportunity.title);
            for warning in warnings {
                println!("  ! {warning}");
            }
            println!("  Run `sentri show {}` to review it.", item.id);
        }
        AddOutcome::Duplicate(item) => {
            println!(
                "Already in SENTRI as #{}: {}",
                item.id, item.opportunity.title
            );
        }
    }
    Ok(())
}

async fn edit(
    app: &Sentri,
    id: OpportunityId,
    fields: FieldArgs,
    set: &[String],
    reset: &[String],
    notes: Option<String>,
    priority: Option<String>,
) -> Result<()> {
    let current = app.store().get(id).await?.opportunity;
    let mut values = overrides(fields).values(&current);
    for pair in set {
        let (field, value) = pair
            .split_once('=')
            .with_context(|| format!("expected FIELD=VALUE, got {pair:?}"))?;
        values.push((field.trim().parse::<Field>()?, value.to_owned()));
    }
    let reset: Vec<Field> = reset
        .iter()
        .map(|f| f.trim().parse::<Field>())
        .collect::<Result<_, _>>()?;
    let annotations = if notes.is_some() || priority.is_some() {
        let mut a = app.edit_state(id).await?.annotations;
        if let Some(notes) = notes {
            a.notes = Some(notes).filter(|n| !n.trim().is_empty());
        }
        if let Some(p) = priority {
            a.priority = Some(
                sentri_core::Priority::from_db(&p)
                    .with_context(|| format!("priority must be low, medium or high, not {p:?}"))?,
            );
        }
        Some(a)
    } else {
        None
    };
    app.save_edit(id, &values, &reset, annotations.as_ref())
        .await?;
    let state = app.edit_state(id).await?;
    println!("Updated #{id}: {}", state.effective.title);
    for o in &state.overrides {
        println!(
            "  ✎ {:<14} {}  (detected: {})",
            o.field.label(),
            o.value,
            Some(o.field.get(&state.detected))
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "—".into())
        );
    }
    Ok(())
}

async fn schedule(app: &Sentri, id: OpportunityId) -> Result<()> {
    for e in app.schedule(id).await? {
        println!(
            "  {} {:<14} {}  {}",
            e.kind.icon(),
            e.kind.label(),
            when(e.starts_at),
            e.title
        );
    }
    println!("Added to SENTRI's calendar. This does not register you for it.");
    Ok(())
}

async fn reclassify(app: &Sentri, apply: bool, undo: Option<String>) -> Result<()> {
    if let Some(batch) = undo {
        let restored = app.undo_reclassification(&batch).await?;
        println!("Restored {restored} stance(s) from batch {batch}.");
        return Ok(());
    }
    let (batch, changes) = app.reclassify_news(apply).await?;
    for c in &changes {
        println!(
            "  #{:<5} {:<12} → {:<12} {}",
            c.id,
            c.old.map_or("—", sentri_core::Stance::label),
            c.new.label(),
            c.title
        );
    }
    match (apply, changes.is_empty()) {
        (_, true) => println!("Nothing to change."),
        (false, false) => println!(
            "{} change(s). Dry run: run with --apply to write them.",
            changes.len()
        ),
        (true, false) => println!(
            "Applied {} change(s). Undo with: sentri reclassify-news --undo {batch}",
            changes.len()
        ),
    }
    Ok(())
}

fn terminal(config: &Config) {
    let d = sentri_tui::graphics::Graphics::diagnose(config.ui.images);
    println!("Images in this terminal");
    for (label, value) in d.rows() {
        println!("  {label:<13} {value}");
    }
    if d.mode != sentri_app::ImageMode::Auto {
        println!("Tip: images = \"auto\" (the default) picks the best protocol by itself.");
    }
}

async fn calendar_doctor(app: &Sentri) -> Result<()> {
    let d = sentri_app::google::diagnose(&app.config().calendar.credentials_path());
    println!("Google Calendar setup");
    for c in &d.checks {
        println!(
            "  {} {:<24} {}",
            if c.ok { "✓" } else { "✗" },
            c.label,
            c.detail
        );
    }
    let connected = app.google_status().await?.is_connected();
    println!("Connected: {}", if connected { "yes" } else { "no" });
    if !connected && !d.next_steps.is_empty() {
        println!("Next steps:");
        for step in &d.next_steps {
            println!("  • {step}");
        }
    }
    Ok(())
}

/// Opens a link in the system browser. Without one (SSH, a text console)
/// the link the caller printed is enough.
fn open_url(url: &str) {
    if let Err(e) = sentri_app::browser::open(url)
        && !e.is_no_browser()
    {
        eprintln!("Could not open the browser: {e}");
    }
}

/// Local date and time, or just the date for all-day values.
fn when(d: chrono::DateTime<chrono::Utc>) -> String {
    if sentri_core::dates::is_all_day(d) {
        d.format("%a %Y-%m-%d (all day)").to_string()
    } else {
        d.with_timezone(&chrono::Local)
            .format("%a %Y-%m-%d %H:%M")
            .to_string()
    }
}

/// The query for `feed`, `search` and the per-view commands. Fails on
/// combinations that cannot mean anything (two date filters, a range that
/// ends before it starts).
fn feed_query(view: FeedView, f: &FeedArgs) -> Result<FeedQuery> {
    use cli::{FromArg, ModalityArg, SourceArg, StatusArg};
    let mut modalities: Vec<sentri_core::Modality> = Vec::new();
    let mut worldwide = f.global;
    for m in &f.modality {
        match m {
            ModalityArg::Modality(m) if !modalities.contains(m) => modalities.push(*m),
            ModalityArg::Modality(_) => {}
            ModalityArg::Global => worldwide = true,
        }
    }
    if f.remote && !modalities.contains(&sentri_core::Modality::Online) {
        modalities.push(sentri_core::Modality::Online);
    }
    let (mut sources, mut source_names) = (Vec::new(), Vec::new());
    for s in &f.source {
        match s {
            SourceArg::Kind(kind) => sources.push(*kind),
            SourceArg::Name(name) => source_names.push(name.clone()),
        }
    }
    let from_day = match &f.from {
        Some(FromArg::Day(day)) => Some(*day),
        Some(FromArg::Source(name)) => {
            source_names.push(name.clone());
            None
        }
        None => None,
    };
    let date = match (f.date, from_day, f.to) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            anyhow::bail!("use either --date or --from/--to, not both")
        }
        (date, None, None) => date,
        (None, from, to) => {
            // Open ends: far enough for any stored date, and still valid
            // local midnights.
            let from =
                from.unwrap_or(chrono::NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or_default());
            let to =
                to.unwrap_or(chrono::NaiveDate::from_ymd_opt(2999, 12, 31).unwrap_or_default());
            if to < from {
                anyhow::bail!("--to {to} is before --from {from}");
            }
            Some(sentri_core::DateFilter::Custom { from, to })
        }
    };
    let mut statuses = Vec::new();
    let mut only_upcoming = f.upcoming;
    for s in &f.status {
        match s {
            StatusArg::Item(status) => statuses.push(*status),
            StatusArg::Upcoming => only_upcoming = true,
        }
    }
    Ok(FeedQuery {
        view,
        text: f.search.clone().filter(|t| !t.trim().is_empty()),
        technologies: f.technology.clone(),
        worldwide,
        sources,
        categories: f.category.clone(),
        modalities,
        language: f.language,
        location: f.location.clone(),
        cities: f.city.clone(),
        countries: f.country.clone(),
        regions: f.region.clone(),
        kinds: f.kind.clone(),
        statuses,
        date,
        source_names,
        price: match (f.free, f.paid) {
            (true, _) => Some(PriceFilter::Free),
            (false, true) => Some(PriceFilter::Paid),
            (false, false) => None,
        },
        with_certificate: f.certificate,
        with_prizes: f.prizes,
        with_travel: f.travel,
        open_to_country: f.eligible,
        only_upcoming,
        min_score: f.min_score,
        sort: f.sort.into(),
        limit: Some(f.limit),
        ..FeedQuery::default()
    })
}

async fn list(app: &Sentri, view: FeedView, filters: &FeedArgs) -> Result<()> {
    let mut query = feed_query(view, filters)?;
    // News is a kind too: asking for it looks beyond opportunities.
    if view == FeedView::Discover && !query.kinds.is_empty() {
        query.view = FeedView::All;
    }
    // Open Source starts with the projects of the week, as in the interface.
    if view == FeedView::OpenSource && query.sort == sentri_core::SortOrder::Relevance {
        query.sort = sentri_core::SortOrder::Trending;
    }
    let items = app.feed(&query).await?;
    print!("{}", output::feed(&items));
    Ok(())
}

async fn toggle(app: &Sentri, id: i64, flag: sentri_core::Flag) -> Result<()> {
    let state = app.toggle(OpportunityId(id), flag).await?;
    let verb = if state.get(flag) { "set" } else { "cleared" };
    println!("#{id}: {flag} {verb}");
    Ok(())
}

async fn status(app: &Sentri) -> Result<()> {
    let s = app.stats().await?;
    println!("Database   {}", app.config().database_path().display());
    println!(
        "Total {}  · new 24h {}  · liked {}  · saved {}  · applied {}  · upcoming deadlines {}",
        s.total, s.new_since, s.liked, s.saved, s.applied, s.upcoming_deadlines
    );
    let runs = app.store().latest_runs().await?;
    if runs.is_empty() {
        println!("No collection runs yet.");
    }
    for run in runs {
        println!(
            "  {:<28} {:?}  seen {} new {}  {}{}",
            run.source_name,
            run.status,
            run.items_seen,
            run.items_new,
            run.started_at.format("%Y-%m-%d %H:%M"),
            run.error
                .map(|e| format!("  error: {e}"))
                .unwrap_or_default()
        );
    }
    Ok(())
}

async fn collect(app: &Sentri, only: Option<&str>) -> Result<()> {
    if let Some(name) = only
        && app.config().source(name).is_none()
    {
        anyhow::bail!("no source named {name:?}; see `sentri sources`");
    }
    let reports = app.collect(only).await;
    if reports.is_empty() {
        println!(
            "No enabled sources. Enable some in the [[sources]] section of the configuration."
        );
    }
    for report in reports {
        match report.result {
            Ok(_) if report.note.is_some() => println!(
                "  · {:<28} {}",
                report.source,
                report.note.as_deref().unwrap_or_default()
            ),
            Ok((seen, new)) => println!("  ✓ {:<28} {seen} seen, {new} new", report.source),
            Err(error) => println!("  ✗ {:<28} {error}", report.source),
        }
    }
    Ok(())
}

async fn sources(app: &Sentri) -> Result<()> {
    let runs = app.store().latest_runs().await?;
    for source in &app.config().sources {
        let run = runs.iter().find(|r| r.source_name == source.name);
        println!(
            "{} [{:<3}] {:<28} {}",
            if source.enabled { "●" } else { "○" },
            source.kind.badge(),
            source.name,
            run.map_or_else(
                || "never run".to_owned(),
                |r| format!(
                    "{:?} {} · seen {} new {}{}",
                    r.status,
                    r.started_at.format("%Y-%m-%d %H:%M"),
                    r.items_seen,
                    r.items_new,
                    r.error
                        .as_deref()
                        .map(|e| format!(" · {e}"))
                        .unwrap_or_default()
                )
            )
        );
    }
    Ok(())
}

/// Resolves on Ctrl-C or SIGTERM (what systemd sends on stop).
async fn shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn backup(app: &Sentri, target: PathBuf) -> Result<()> {
    app.store().backup(&target).await?;
    println!("Backup written to {}", target.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use clap::Parser;
    use sentri_core::{
        Category, DateFilter, FeedView, ItemStatus, Modality, Region, SortOrder, SourceKind,
    };

    use super::*;

    fn query(args: &[&str]) -> Result<FeedQuery> {
        let mut command_line = vec!["sentri", "feed"];
        command_line.extend_from_slice(args);
        let cli = Cli::try_parse_from(command_line).map_err(|e| anyhow::anyhow!("{e}"))?;
        let Some(Command::Feed { view, filters }) = cli.command else {
            panic!("expected feed");
        };
        feed_query(view.into(), &filters)
    }

    fn day(s: &str) -> chrono::NaiveDate {
        chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn combines_every_filter_into_one_query() {
        let q = query(&[
            "--view",
            "recommended",
            "--search",
            "backend intern",
            "--technology",
            "rust",
            "--tech",
            "PostgreSQL",
            "--country",
            "pe",
            "--region",
            "latam",
            "--modality",
            "hybrid",
            "--modality",
            "global",
            "--remote",
            "--category",
            "job",
            "--status",
            "read",
            "--status",
            "saved",
            "--status",
            "upcoming",
            "--source",
            "remotive",
            "--source",
            "gdg-lima",
            "--from",
            "2026-12-01",
            "--to",
            "2026-12-31",
            "--sort",
            "technology",
        ])
        .unwrap();
        assert_eq!(q.view, FeedView::Recommended);
        assert_eq!(q.text.as_deref(), Some("backend intern"));
        assert_eq!(q.technologies, ["rust", "PostgreSQL"]);
        assert_eq!(q.countries, ["PE"]);
        assert_eq!(q.regions, [Region::LatinAmerica]);
        assert_eq!(q.modalities, [Modality::Hybrid, Modality::Online]);
        assert!(q.worldwide);
        assert_eq!(q.categories, [Category::Job]);
        assert_eq!(q.statuses, [ItemStatus::Read, ItemStatus::Saved]);
        assert!(q.only_upcoming);
        assert_eq!(q.sources, [SourceKind::Remotive]);
        assert_eq!(q.source_names, ["gdg-lima"]);
        assert_eq!(
            q.date,
            Some(DateFilter::Custom {
                from: day("2026-12-01"),
                to: day("2026-12-31")
            })
        );
        assert_eq!(q.sort, SortOrder::Technology);
    }

    #[test]
    fn open_ended_ranges_and_the_old_from_source() {
        let q = query(&["--from", "2026-12-01"]).unwrap();
        assert!(
            matches!(q.date, Some(DateFilter::Custom { from, .. }) if from == day("2026-12-01"))
        );
        let q = query(&["--to", "2026-12-31"]).unwrap();
        assert!(matches!(q.date, Some(DateFilter::Custom { to, .. }) if to == day("2026-12-31")));
        let q = query(&["--from", "gdg-lima"]).unwrap();
        assert_eq!(q.source_names, ["gdg-lima"], "--from NAME still works");
        assert_eq!(q.date, None);
        let q = query(&["--global"]).unwrap();
        assert!(q.worldwide && q.modalities.is_empty());
        assert_eq!(query(&[]).unwrap().text, None);
        assert_eq!(query(&[]).unwrap().language, None, "as in the profile");
        let q = query(&["--lang", "es"]).unwrap();
        assert_eq!(q.language, Some(sentri_core::Language::Spanish));
    }

    #[test]
    fn rejects_invalid_values_with_the_valid_ones() {
        let err = |args: &[&str]| query(args).unwrap_err().to_string();
        assert!(err(&["--from", "2026-13-01"]).contains("YYYY-MM-DD"));
        assert!(err(&["--to", "next week"]).contains("YYYY-MM-DD"));
        assert!(err(&["--from", "2026-12-31", "--to", "2026-12-01"]).contains("before"));
        assert!(err(&["--date", "week", "--from", "2026-12-01"]).contains("not both"));
        assert!(err(&["--modality", "teleport"]).contains("remote, hybrid, onsite, global"));
        assert!(err(&["--language", "klingon"]).contains("spanish"));
        assert!(err(&["--status", "maybe"]).contains("read"));
        assert!(err(&["--category", "pets"]).contains("hackathon"));
        assert!(err(&["--source", "no way!"]).contains("sentri sources"));
        assert!(err(&["--sort", "luck"]).contains("technology"));
        assert!(err(&["--region", "mars"]).contains("europe"));
    }
}
