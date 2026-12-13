//! `sentri calendar …`: entries, Google Calendar authorization and sync.
//! Every write to Google (create, update, delete, revoke) asks first;
//! `--yes` answers for you, and without a terminal the command refuses
//! instead of guessing.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::{Result, bail};
use chrono::{DateTime, Duration, Local, Utc};
use sentri_app::secrets::StoreStatus;
use sentri_app::{Connection, EventForm, Published, Sentri, SyncTrigger};
use sentri_core::calendar::{DateSource, Field, Origin, SyncState};
use sentri_core::{CalendarEntry, OpportunityId};

use crate::cli::{CalendarAuthCommand, CalendarCommand, EventArgs};

pub async fn run(app: &Sentri, days: i64, command: Option<CalendarCommand>) -> Result<()> {
    match command {
        None => list(app, days).await,
        Some(CalendarCommand::List { days }) => list(app, days).await,
        Some(CalendarCommand::Auth(command)) => auth(app, command).await,
        Some(CalendarCommand::Sync) => sync(app).await,
        Some(CalendarCommand::Create {
            title,
            event,
            google,
            yes,
        }) => create(app, &title.join(" "), &event, google, yes).await,
        Some(CalendarCommand::Add {
            id,
            title,
            event,
            google,
            yes,
        }) => add(app, OpportunityId(id), title, &event, google, yes).await,
        Some(CalendarCommand::Publish { id, yes }) => publish(app, id, yes).await,
        Some(CalendarCommand::Delete { id, google, yes }) => delete(app, id, google, yes).await,
        Some(CalendarCommand::Open { id }) => open(app, id).await,
        Some(CalendarCommand::Pending) => pending(app).await,
        Some(CalendarCommand::Resolve {
            id,
            take_google,
            all_google,
            keep_mine,
        }) => resolve(app, id, &take_google, all_google, keep_mine).await,
        Some(CalendarCommand::Unlink { id }) => {
            let entry = app.keep_only_here(id).await?;
            println!(
                "{} stays only in SENTRI; nothing changed in Google.",
                entry.title
            );
            Ok(())
        }
    }
}

/// Asks `question`; `yes` answers it. Without a terminal there is nobody to
/// ask, so it refuses.
fn confirm(question: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !std::io::stdin().is_terminal() {
        bail!("{question} — confirmation needed: run it in a terminal or add --yes");
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim(),
        "y" | "Y" | "yes" | "s" | "si" | "sí"
    ))
}

/// Local date and time; all-day entries show their date only. The zone the
/// event was written in is shown when it differs from yours.
fn when(e: &CalendarEntry) -> String {
    if e.all_day {
        let last = e
            .ends_at
            .map(|end| (end - Duration::days(1)).date_naive())
            .filter(|last| *last > e.starts_at.date_naive());
        return match last {
            Some(last) => format!(
                "{} → {} (all day)",
                e.starts_at.format("%a %Y-%m-%d"),
                last.format("%a %Y-%m-%d")
            ),
            None => e.starts_at.format("%a %Y-%m-%d (all day)").to_string(),
        };
    }
    let local = e.starts_at.with_timezone(&Local);
    let mut text = local.format("%a %Y-%m-%d %H:%M").to_string();
    if let Some(end) = e.ends_at {
        let end = end.with_timezone(&Local);
        if end.date_naive() == local.date_naive() {
            text.push_str(&end.format("–%H:%M").to_string());
        } else {
            text.push_str(&end.format(" → %a %Y-%m-%d %H:%M").to_string());
        }
    }
    let mine = sentri_app::timezone::detect();
    if let Some(zone) = &e.time_zone
        && mine.as_deref() != Some(zone.as_str())
        && let Ok(there) = sentri_core::zone::wall_clock(e.starts_at, zone)
    {
        text = format!("{text} ({} {zone})", there.format("%H:%M"));
    }
    text
}

/// `G` imported from Google, `↑` created here and published, `·` local.
fn origin(e: &CalendarEntry) -> &'static str {
    match (e.origin, e.in_google()) {
        (Origin::Google, _) => "G",
        (Origin::Local, true) => "↑",
        (Origin::Local, false) => "·",
    }
}

fn state(e: &CalendarEntry) -> &'static str {
    match e.sync_state {
        SyncState::Modified => "  [changed here, not published]",
        SyncState::Conflict => "  [conflict: sentri calendar resolve]",
        SyncState::RemoteDeleted => "  [deleted in Google, kept here]",
        SyncState::Local | SyncState::Synced => "",
    }
}

async fn list(app: &Sentri, days: i64) -> Result<()> {
    let now = Utc::now();
    let data = app
        .calendar(now - Duration::hours(12), now + Duration::days(days))
        .await?;
    let mut rows: Vec<(DateTime<Utc>, String)> = data
        .entries
        .iter()
        .map(|e| {
            let user_date = if e.date_source == Some(DateSource::User) {
                "  (date entered by you)"
            } else {
                ""
            };
            (
                e.starts_at,
                format!(
                    "{:>5} {} {}  {}{user_date}{}",
                    e.id,
                    origin(e),
                    when(e),
                    e.title,
                    state(e)
                ),
            )
        })
        .collect();
    for item in &data.suggestions {
        for (kind, date) in sentri_core::calendar::schedulable_dates(&item.opportunity) {
            if date >= now {
                rows.push((
                    date,
                    format!(
                        "      ? {}  {} {}  (not added · sentri calendar add {})",
                        crate::when(date),
                        kind.label(),
                        item.opportunity.title,
                        item.id
                    ),
                ));
            }
        }
    }
    rows.sort_by_key(|(d, _)| *d);
    if rows.is_empty() {
        println!("Nothing in the next {days} days.");
    }
    for (_, text) in rows {
        println!("{text}");
    }
    let status = app.google_status().await?;
    if status.is_connected() {
        println!(
            "\nG = Google Calendar · ↑ published from SENTRI · · only here · last sync: {}",
            status
                .sync
                .last_success_at
                .map_or_else(|| "never".into(), |t| ago(t, now))
        );
    }
    Ok(())
}

fn ago(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - t).num_minutes();
    match minutes {
        ..1 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string(),
    }
}

async fn auth(app: &Sentri, command: CalendarAuthCommand) -> Result<()> {
    match command {
        CalendarAuthCommand::Status => auth_status(app).await,
        CalendarAuthCommand::Connect => {
            println!(
                "SENTRI asks Google for one permission: view and edit events on your calendars\n\
                 (scope calendar.events). No Gmail, Drive, contacts or profile. Nothing is\n\
                 written to Google without your confirmation."
            );
            let connect = app.connect_google(|url| {
                println!("\nOpen this page to authorize (opening your browser):\n{url}\n");
                crate::open_url(url.as_str());
                println!("Waiting for Google (up to 5 minutes, Ctrl-C cancels)…");
            });
            tokio::select! {
                result = connect => result?,
                _ = tokio::signal::ctrl_c() => bail!("cancelled; nothing was saved"),
            }
            println!("Connected. The authorization is in the system keyring.");
            println!("Next: `sentri calendar sync` reads your events.");
            Ok(())
        }
        CalendarAuthCommand::Disconnect { local_only, yes } => {
            let question = if local_only {
                "Forget the Google authorization on this computer (Google keeps it until you revoke it)?"
            } else {
                "Revoke SENTRI's access in your Google account and forget it here?"
            };
            if !confirm(question, yes)? {
                println!("Nothing changed.");
                return Ok(());
            }
            let revoked = app.disconnect_google(!local_only).await?;
            if revoked {
                println!("Access revoked in Google and removed from the keyring.");
            } else {
                println!(
                    "Removed from the keyring. To revoke it in Google too: \
                     https://myaccount.google.com/permissions"
                );
            }
            println!("Events already in SENTRI stay available offline.");
            Ok(())
        }
    }
}

async fn auth_status(app: &Sentri) -> Result<()> {
    let s = app.google_status().await?;
    match &s.client {
        Ok(source) => println!("OAuth client: {} (secret never shown)", source.describe()),
        Err(problem) => println!("OAuth client: missing — {problem}"),
    }
    let keyring = match &s.keyring {
        StoreStatus::Available => "available".to_owned(),
        StoreStatus::Locked => "locked (unlock your desktop session)".to_owned(),
        StoreStatus::Unavailable(why) => format!("unavailable: {why}"),
    };
    println!("Keyring:      {keyring}");
    let connection = match &s.connection {
        Connection::Connected => "connected".to_owned(),
        Connection::NotConnected => "not connected — sentri calendar auth connect".to_owned(),
        Connection::Unknown(why) => format!("unknown ({why})"),
    };
    println!("Google:       {connection}");
    println!("Calendar:     {}", s.calendar_id);
    let now = Utc::now();
    println!(
        "Last sync:    {}",
        s.sync
            .last_success_at
            .map_or_else(|| "never".into(), |t| ago(t, now))
    );
    if let Some(error) = &s.sync.last_error {
        println!("Last error:   {error}");
    }
    if let Some(retry) = s.sync.retry_at.filter(|r| *r > now) {
        println!(
            "Retry after:  {}",
            retry.with_timezone(&Local).format("%H:%M")
        );
    }
    match s.next_auto {
        Some(next) if next > now => println!(
            "Next auto:    {} (while SENTRI is open)",
            next.with_timezone(&Local).format("%H:%M")
        ),
        Some(_) => println!("Next auto:    due"),
        None => println!("Next auto:    off"),
    }
    if s.pending > 0 {
        println!(
            "Pending:      {} entries (sentri calendar pending)",
            s.pending
        );
    }
    Ok(())
}

pub async fn sync(app: &Sentri) -> Result<()> {
    let report = app.sync_google(SyncTrigger::Manual).await?;
    let a = report.applied;
    println!(
        "{} sync: {} new, {} updated, {} removed, {} conflicts, {} kept (deleted in Google){}",
        if report.full { "Full" } else { "Incremental" },
        a.inserted,
        a.updated,
        a.removed,
        a.conflicts,
        a.kept_deleted,
        if report.skipped > 0 {
            format!(", {} unreadable skipped", report.skipped)
        } else {
            String::new()
        }
    );
    if a.conflicts > 0 {
        println!("Conflicts keep both versions: sentri calendar pending");
    }
    Ok(())
}

fn form(
    title: String,
    event: &EventArgs,
    fallback_date: Option<chrono::NaiveDate>,
) -> Result<EventForm> {
    let date = |text: &Option<String>| {
        text.as_deref()
            .map(EventForm::parse_date)
            .transpose()
            .map_err(anyhow::Error::msg)
    };
    let time = |text: &Option<String>| {
        text.as_deref()
            .map(EventForm::parse_time)
            .transpose()
            .map_err(anyhow::Error::msg)
    };
    Ok(EventForm {
        title,
        description: event.description.clone(),
        location: event.location.clone(),
        date: date(&event.date)?.or(fallback_date),
        start: time(&event.start)?,
        end: time(&event.end)?,
        end_date: date(&event.end_date)?,
        zone: event.zone.clone(),
        ..EventForm::default()
    })
}

/// Publishes after asking; prints what happened.
async fn publish_confirmed(app: &Sentri, entry: &CalendarEntry, yes: bool) -> Result<()> {
    let question = format!(
        "Create \"{}\" ({}) in Google Calendar ({})?",
        entry.title,
        when(entry),
        app.config().calendar.google_calendar
    );
    if !confirm(&question, yes)? {
        println!(
            "Kept only in SENTRI (publish later with: sentri calendar publish {}).",
            entry.id
        );
        return Ok(());
    }
    let (entry, _) = app.publish_entry(entry.id).await?;
    println!("Created in Google Calendar.");
    if let Some(link) = entry.google.and_then(|g| g.html_link) {
        println!("{link}");
    }
    Ok(())
}

async fn create(
    app: &Sentri,
    title: &str,
    event: &EventArgs,
    google: bool,
    yes: bool,
) -> Result<()> {
    let zone = app.default_zone()?;
    let new = form(title.to_owned(), event, None)?
        .to_entry(&zone)
        .map_err(anyhow::Error::msg)?;
    let entry = app.create_entry(&new).await?;
    println!(
        "Created entry {}: {}  {}",
        entry.id,
        when(&entry),
        entry.title
    );
    if google {
        publish_confirmed(app, &entry, yes).await?;
    }
    Ok(())
}

async fn add(
    app: &Sentri,
    id: OpportunityId,
    title: Option<String>,
    event: &EventArgs,
    google: bool,
    yes: bool,
) -> Result<()> {
    let draft = app.opportunity_draft(id).await?;
    let typed_date = event.date.is_some() || event.start.is_some();
    let source_date = draft.starts_at.filter(|_| !typed_date);
    let mut input = form(title.unwrap_or_else(|| draft.title.clone()), event, None)?;
    input.kind = draft.kind;
    input.description = input.description.or_else(|| draft.description.clone());
    input.location = input.location.or_else(|| draft.location.clone());
    let new = match source_date {
        // The source's own date and time, untouched.
        Some(at) => sentri_app::NewEntry {
            kind: draft.kind,
            title: input.title.clone(),
            starts_at: at,
            ends_at: draft.ends_at,
            all_day: draft.all_day,
            notes: input.description.clone(),
            location: input.location.clone(),
            time_zone: None,
        },
        None if input.date.is_none() => bail!(
            "this opportunity has no published date; give one with --date YYYY-MM-DD \
             (and --start HH:MM). SENTRI does not guess dates."
        ),
        None => input
            .to_entry(&app.default_zone()?)
            .map_err(anyhow::Error::msg)?,
    };
    let date_source = if source_date.is_some() {
        DateSource::Confirmed
    } else {
        DateSource::User
    };
    let entry = app.add_opportunity_event(id, &new, date_source).await?;
    println!(
        "Added {} {}: {}  {}{}",
        entry.kind.label(),
        entry.id,
        when(&entry),
        entry.title,
        if date_source == DateSource::User {
            "  (date entered by you, not published by the source)"
        } else {
            "  (date published by the source)"
        }
    );
    println!("This does not register you for it.");
    if google {
        publish_confirmed(app, &entry, yes).await?;
    }
    Ok(())
}

async fn publish(app: &Sentri, id: i64, yes: bool) -> Result<()> {
    let entry = app.calendar_entry(id).await?;
    let question = match entry.sync_state {
        SyncState::Synced => {
            println!("Already up to date in Google Calendar.");
            return Ok(());
        }
        SyncState::Modified => format!(
            "Send your changes of \"{}\" to Google Calendar (replaces its title, description, \
             location and times there)?",
            entry.title
        ),
        SyncState::RemoteDeleted => format!(
            "\"{}\" was deleted in Google. Create it there again?",
            entry.title
        ),
        SyncState::Conflict => bail!(
            "\"{}\" changed here and in Google; resolve it first: sentri calendar resolve {id}",
            entry.title
        ),
        SyncState::Local => format!(
            "Create \"{}\" ({}) in Google Calendar?",
            entry.title,
            when(&entry)
        ),
    };
    if !confirm(&question, yes)? {
        println!("Nothing was sent.");
        return Ok(());
    }
    let (entry, outcome) = app.publish_entry(id).await?;
    println!(
        "{} in Google Calendar.",
        match outcome {
            Published::Created => "Created",
            Published::Updated => "Updated",
            Published::AlreadySynced => "Already up to date",
        }
    );
    if let Some(link) = entry.google.and_then(|g| g.html_link) {
        println!("{link}");
    }
    Ok(())
}

async fn delete(app: &Sentri, id: i64, google: bool, yes: bool) -> Result<()> {
    let entry = app.calendar_entry(id).await?;
    if google {
        if !entry.in_google() {
            bail!(
                "\"{}\" is not in Google Calendar; delete it here without --google",
                entry.title
            );
        }
        let question = format!(
            "DELETE \"{}\" ({}) FROM GOOGLE CALENDAR, and here?",
            entry.title,
            when(&entry)
        );
        if !confirm(&question, yes)? {
            println!("Nothing was deleted.");
            return Ok(());
        }
        app.delete_entry_in_google(id).await?;
        println!("Deleted in Google Calendar and in SENTRI.");
        return Ok(());
    }
    let question = if entry.in_google() {
        format!(
            "Delete \"{}\" from SENTRI only? It stays in Google Calendar.",
            entry.title
        )
    } else {
        format!("Delete \"{}\"?", entry.title)
    };
    if !confirm(&question, yes)? {
        println!("Nothing was deleted.");
        return Ok(());
    }
    app.delete_entry(id).await?;
    if entry.in_google() {
        println!("Deleted here; it is still in Google Calendar (use --google to delete it there).");
    } else {
        println!("Deleted.");
    }
    Ok(())
}

async fn open(app: &Sentri, id: i64) -> Result<()> {
    let entry = app.calendar_entry(id).await?;
    let Some(link) = entry.google.and_then(|g| g.html_link) else {
        bail!("this entry is not in Google Calendar");
    };
    println!("{link}");
    crate::open_url(&link);
    Ok(())
}

async fn pending(app: &Sentri) -> Result<()> {
    let entries = app.pending_calendar_entries().await?;
    if entries.is_empty() {
        println!("Nothing pending: SENTRI and Google Calendar agree.");
    }
    for e in entries {
        println!(
            "{:>5} {} {}  {}{}",
            e.id,
            origin(&e),
            when(&e),
            e.title,
            state(&e)
        );
    }
    Ok(())
}

async fn resolve(
    app: &Sentri,
    id: i64,
    take_google: &[String],
    all_google: bool,
    keep_mine: bool,
) -> Result<()> {
    let entry = app.calendar_entry(id).await?;
    let Some(conflict) = app.entry_conflict(id).await? else {
        bail!("\"{}\" has no conflict", entry.title);
    };
    let mine = entry.fields();
    let changed = mine.changed(&conflict.remote);
    let fields: Vec<Field> = if all_google {
        changed.clone()
    } else if keep_mine {
        Vec::new()
    } else if take_google.is_empty() {
        println!("\"{}\" changed here and in Google Calendar:", entry.title);
        for field in &changed {
            println!("  {:<12} here:   {}", field.label(), show(&mine, *field));
            println!("  {:<12} Google: {}", "", show(&conflict.remote, *field));
        }
        println!(
            "\nChoose: --take-google {} · --all-google · --keep-mine",
            changed
                .iter()
                .map(|f| f.label().replace(' ', "-"))
                .collect::<Vec<_>>()
                .join(",")
        );
        return Ok(());
    } else {
        take_google
            .iter()
            .map(|name| Field::parse(name).ok_or_else(|| anyhow::anyhow!("unknown field {name:?}")))
            .collect::<Result<_>>()?
    };
    let resolved = app.resolve_conflict(id, &fields).await?;
    if resolved.sync_state == SyncState::Synced {
        println!("Resolved: SENTRI now matches Google Calendar.");
    } else {
        println!(
            "Resolved here. Google still has its version; send yours with: sentri calendar publish {id}"
        );
    }
    Ok(())
}

fn show(fields: &sentri_core::calendar::EventFields, field: Field) -> String {
    let at = |t: DateTime<Utc>| {
        if fields.all_day {
            t.format("%Y-%m-%d").to_string()
        } else {
            t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string()
        }
    };
    match field {
        Field::Title => fields.title.clone(),
        Field::Description => fields.description.clone().unwrap_or_else(|| "—".into()),
        Field::Location => fields.location.clone().unwrap_or_else(|| "—".into()),
        Field::Start => at(fields.starts_at),
        Field::End => fields.ends_at.map_or_else(|| "—".into(), at),
        Field::AllDay => if fields.all_day { "yes" } else { "no" }.into(),
        Field::TimeZone => fields.time_zone.clone().unwrap_or_else(|| "local".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmation_is_never_assumed_without_a_terminal() {
        assert!(confirm("Delete it from Google Calendar?", true).unwrap());
        if !std::io::stdin().is_terminal() {
            let err = confirm("Delete it from Google Calendar?", false).unwrap_err();
            assert!(err.to_string().contains("--yes"));
        }
    }
}
