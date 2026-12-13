//! Calendar views inspired by Google Calendar: month grid, week columns,
//! day agenda and an upcoming list. Scheduled entries are solid; dated
//! opportunities not yet added appear dimmed as suggestions. A marker
//! tells where each entry lives: `▪` SENTRI only, `↑` published to Google,
//! `G` imported from Google, `·` suggestion; `!` asks for attention.

use chrono::{Datelike, Duration, Local, NaiveDate, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use sentri_app::Connection;
use sentri_core::EntryKind;
use sentri_core::calendar::SyncState;

use super::widgets::panel;
use crate::state::calendar::{
    CalInput, CalItem, CalView, CalendarState, ConflictChoice, Dialog, first_of_month,
    week_start_on,
};
use crate::theme::Theme;
use sentri_core::calendar::Field;

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const WEEKDAYS_SUNDAY: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

const fn weekdays(c: &CalendarState) -> [&'static str; 7] {
    if c.sunday_first {
        WEEKDAYS_SUNDAY
    } else {
        WEEKDAYS
    }
}

fn item_color(theme: &Theme, item: &CalItem) -> Color {
    match (item.kind, item.category) {
        (EntryKind::Deadline, _) => theme.p.orange,
        (EntryKind::Reminder, _) => theme.p.yellow,
        (EntryKind::Personal, _) => theme.p.purple,
        (_, Some(category)) => theme.category_color(category),
        _ => theme.p.aqua,
    }
}

fn item_span<'a>(theme: &Theme, item: &'a CalItem, width: usize, selected: bool) -> Line<'a> {
    let color = item_color(theme, item);
    let mut style = Style::new().fg(color);
    if !item.is_scheduled() {
        style = style.add_modifier(Modifier::DIM);
    }
    if selected {
        style = style.add_modifier(Modifier::REVERSED);
    }
    let marker = format!(
        "{}{}",
        item.source().marker(),
        if matches!(item.sync_state(), SyncState::Local | SyncState::Synced) {
            ""
        } else {
            "!"
        }
    );
    let time = item
        .time
        .as_deref()
        .map(|t| format!("{t} "))
        .unwrap_or_default();
    let text: String = format!("{marker}{}{time}{}", item.kind.icon(), item.title)
        .chars()
        .take(width)
        .collect();
    Line::from(Span::styled(text, style))
}

pub fn render(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    let side_width = if area.width >= 110 { 38 } else { 0 };
    let [main, side] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(side_width)]).areas(area);
    let title = match c.view {
        CalView::Month => c.cursor.format("%B %Y").to_string(),
        CalView::Week => {
            let start = week_start_on(c.cursor, c.sunday_first);
            format!("Week of {}", start.format("%d %b %Y"))
        }
        CalView::Day => c.cursor.format("%A %d %B %Y").to_string(),
        CalView::Agenda => format!("Agenda from {}", c.cursor.format("%d %b %Y")),
    };
    let heading = format!("▦ {title} · {} view", c.view.label());
    let block = panel(theme, &heading, true).title_bottom(google_line(c, theme));
    let inner = block.inner(main);
    frame.render_widget(block, main);
    let [body, help] = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    match c.view {
        CalView::Month => month(frame, body, c, theme),
        CalView::Week => week(frame, body, c, theme),
        CalView::Day => day(frame, body, c, theme, c.cursor),
        CalView::Agenda => agenda(frame, body, c, theme),
    }
    frame.render_widget(
        Paragraph::new(Span::styled(
            "←→ day · ↑↓ week · < > period · t today · v view · J/K pick · Enter details · a add · + new · e edit · x delete · p publish · o open · g sync",
            theme.muted(),
        )),
        help,
    );
    if side_width > 0 {
        let block = panel(theme, "Selected day", false);
        let inner = block.inner(side);
        frame.render_widget(block, side);
        day(frame, inner, c, theme, c.cursor);
    }
    draw_input(frame, area, c, theme);
}

fn ago(t: chrono::DateTime<Utc>) -> String {
    let minutes = (Utc::now() - t).num_minutes();
    match minutes {
        ..1 => "just now".into(),
        1..60 => format!("{minutes} min ago"),
        60..1440 => format!("{} h ago", minutes / 60),
        _ => t.with_timezone(&Local).format("%d %b %H:%M").to_string(),
    }
}

/// Connection and sync state, from local data only.
fn google_line<'a>(c: &CalendarState, theme: &Theme) -> Line<'a> {
    let Some(g) = &c.google else {
        return Line::default();
    };
    let now = Utc::now();
    let (text, style) = match &g.connection {
        _ if c.syncing => ("Google Calendar: syncing…".to_owned(), theme.accent()),
        Connection::NotConnected => (
            "Google Calendar: not connected · sentri calendar auth connect".to_owned(),
            theme.muted(),
        ),
        Connection::Unknown(why) => (format!("Google Calendar: {why}"), theme.warn()),
        Connection::Connected => {
            let mut parts = vec![format!(
                "Google Calendar: synced {}",
                g.sync.last_success_at.map_or_else(|| "never".into(), ago)
            )];
            let failing = g.sync.failures > 0;
            if failing && let Some(error) = &g.sync.last_error {
                let short: String = error.chars().take(50).collect();
                parts.push(format!("offline view · {short}"));
            }
            match (g.sync.retry_at.filter(|r| *r > now), g.next_auto) {
                (Some(retry), _) => parts.push(format!(
                    "retry {}",
                    retry.with_timezone(&Local).format("%H:%M")
                )),
                (None, Some(next)) if next > now => parts.push(format!(
                    "next {}",
                    next.with_timezone(&Local).format("%H:%M")
                )),
                _ => {}
            }
            if g.pending > 0 {
                parts.push(format!("{} pending", g.pending));
            }
            (
                parts.join(" · "),
                if failing { theme.warn() } else { theme.muted() },
            )
        }
    };
    Line::from(Span::styled(format!(" {text} "), style))
}

fn month(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    let [head, grid] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let cols = Layout::horizontal(vec![Constraint::Fill(1); 7]).split(head);
    for (i, name) in weekdays(c).iter().enumerate() {
        frame.render_widget(
            Paragraph::new(Span::styled(*name, theme.muted())).centered(),
            cols[i],
        );
    }
    let start = week_start_on(first_of_month(c.cursor), c.sunday_first);
    let rows = Layout::vertical(vec![Constraint::Fill(1); 6]).split(grid);
    for (w, row) in rows.iter().enumerate() {
        let cells = Layout::horizontal(vec![Constraint::Fill(1); 7]).split(*row);
        for (d, cell) in cells.iter().enumerate() {
            let date = start + Duration::days(i64::try_from(w * 7 + d).unwrap_or(0));
            day_cell(frame, *cell, c, theme, date);
        }
    }
}

fn day_cell(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme, date: NaiveDate) {
    let in_month = date.month() == c.cursor.month();
    let is_cursor = date == c.cursor;
    let is_today = date == c.today;
    let border = if is_cursor {
        Style::new().fg(theme.p.yellow)
    } else {
        Style::new().fg(theme.p.bg2)
    };
    let block = Block::new()
        .borders(Borders::TOP | Borders::LEFT)
        .border_style(border);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let number_style = match (is_today, in_month) {
        (true, _) => theme.badge(theme.p.orange),
        (false, true) => Style::new().fg(theme.p.fg).add_modifier(Modifier::BOLD),
        (false, false) => theme.muted(),
    };
    let items = c.items_on(date);
    let capacity = usize::from(inner.height.saturating_sub(1));
    let mut lines = vec![Line::from(vec![
        Span::styled(format!("{:>2}", date.day()), number_style),
        Span::styled(
            if items.len() > 1 {
                format!(" {}●", items.len())
            } else {
                String::new()
            },
            theme.muted(),
        ),
    ])];
    let width = usize::from(inner.width);
    for (i, item) in items.iter().enumerate() {
        if i + 1 == capacity && items.len() > capacity {
            lines.push(Line::from(Span::styled(
                format!("+{} more", items.len() - i),
                theme.muted(),
            )));
            break;
        }
        if i >= capacity {
            break;
        }
        lines.push(item_span(theme, item, width, is_cursor && i == c.selected));
    }
    frame.render_widget(Paragraph::new(lines), inner);
}

fn week(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    let start = week_start_on(c.cursor, c.sunday_first);
    let cols = Layout::horizontal(vec![Constraint::Fill(1); 7]).split(area);
    for (i, col) in cols.iter().enumerate() {
        let date = start + Duration::days(i64::try_from(i).unwrap_or(0));
        let selected = date == c.cursor;
        let style = if date == c.today {
            theme.badge(theme.p.orange)
        } else if selected {
            Style::new().fg(theme.p.yellow).add_modifier(Modifier::BOLD)
        } else {
            theme.muted()
        };
        let mut lines = vec![
            Line::from(Span::styled(
                format!("{} {}", weekdays(c)[i], date.day()),
                style,
            )),
            Line::default(),
        ];
        let width = usize::from(col.width.saturating_sub(1));
        for (n, item) in c.items_on(date).iter().enumerate() {
            lines.push(item_span(theme, item, width, selected && n == c.selected));
        }
        let border = if selected {
            theme.border(true)
        } else {
            Style::new().fg(theme.p.bg2)
        };
        frame.render_widget(
            Paragraph::new(lines).block(Block::new().borders(Borders::LEFT).border_style(border)),
            *col,
        );
    }
}

fn day(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme, date: NaiveDate) {
    let items = c.items_on(date);
    let mut lines = vec![
        Line::from(Span::styled(
            date.format("%A %d %B").to_string(),
            theme.title(),
        )),
        Line::default(),
    ];
    if items.is_empty() {
        lines.push(Line::from(Span::styled(
            "Nothing this day. Press + to add an entry.",
            theme.muted(),
        )));
    }
    for (i, item) in items.iter().enumerate() {
        let selected = i == c.selected;
        let time = item.time.clone().unwrap_or_else(|| "all day".into());
        lines.push(Line::from(vec![
            Span::styled(if selected { "▌" } else { " " }, theme.accent()),
            Span::styled(format!("{time:<8}"), theme.muted()),
            Span::styled(
                format!("{} {}", item.kind.icon(), item.kind.label()),
                Style::new().fg(item_color(theme, item)),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                item.title.as_str(),
                if selected {
                    Style::new().add_modifier(Modifier::BOLD)
                } else {
                    Style::new()
                },
            ),
        ]));
        let note = match (item.source(), item.sync_state()) {
            (crate::state::calendar::Source::Suggestion, _) => {
                Some("suggestion · a adds it to your calendar".to_owned())
            }
            (_, SyncState::Modified) => Some("changed here · p publishes it".to_owned()),
            (_, SyncState::Conflict) => Some("conflict · Enter to resolve".to_owned()),
            (_, SyncState::RemoteDeleted) => Some("deleted in Google · kept here".to_owned()),
            (source, _) => Some(source.label().to_owned()),
        };
        if let Some(note) = note {
            lines.push(Line::from(Span::styled(format!("  {note}"), theme.muted())));
        }
    }
    frame.render_widget(Paragraph::new(lines), area);
}

fn agenda(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    let mut lines = Vec::new();
    let mut last: Option<NaiveDate> = None;
    for (i, item) in c.agenda().iter().enumerate() {
        if last != Some(item.date) {
            lines.push(Line::from(Span::styled(
                item.date.format("%a %d %b").to_string(),
                theme.title(),
            )));
            last = Some(item.date);
        }
        let mut line = item_span(
            theme,
            item,
            usize::from(area.width).saturating_sub(4),
            i == c.selected,
        );
        line.spans.insert(0, Span::raw("  "));
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "No upcoming dates. Add opportunities with a, or entries with +.",
            theme.muted(),
        )));
    }
    let skip = c.selected.saturating_sub(usize::from(area.height) / 2);
    frame.render_widget(
        Paragraph::new(lines).scroll((u16::try_from(skip).unwrap_or(0), 0)),
        area,
    );
}

/// Date and time of an entry in your zone, with its own zone when it
/// differs.
fn entry_when(e: &sentri_core::CalendarEntry) -> String {
    if e.all_day {
        let last = e
            .ends_at
            .map(|end| (end - Duration::days(1)).date_naive())
            .filter(|last| *last > e.starts_at.date_naive());
        return match last {
            Some(last) => format!(
                "{} → {} · all day",
                e.starts_at.format("%a %d %b %Y"),
                last.format("%a %d %b %Y")
            ),
            None => format!("{} · all day", e.starts_at.format("%a %d %b %Y")),
        };
    }
    let start = e.starts_at.with_timezone(&Local);
    let mut text = start.format("%a %d %b %Y · %H:%M").to_string();
    if let Some(end) = e.ends_at.map(|t| t.with_timezone(&Local)) {
        let format = if end.date_naive() == start.date_naive() {
            "–%H:%M"
        } else {
            " → %a %d %b %H:%M"
        };
        text.push_str(&end.format(format).to_string());
    }
    if let Some(zone) = &e.time_zone
        && let Ok(there) = sentri_core::zone::wall_clock(e.starts_at, zone)
        && there != start.naive_local()
    {
        text = format!("{text} ({} in {zone})", there.format("%H:%M"));
    }
    text
}

fn state_label(e: &sentri_core::CalendarEntry) -> &'static str {
    e.sync_state.label()
}

fn detail(frame: &mut Frame, area: Rect, e: &sentri_core::CalendarEntry, theme: &Theme) {
    let source = if e.origin == sentri_core::calendar::Origin::Google {
        crate::state::calendar::Source::Google
    } else if e.in_google() {
        crate::state::calendar::Source::Published
    } else {
        crate::state::calendar::Source::Local
    };
    let row = |label: &'static str, value: String| {
        Line::from(vec![
            Span::styled(format!("{label:<10}"), theme.muted()),
            Span::raw(value),
        ])
    };
    let mut lines = vec![
        Line::from(Span::styled(e.title.clone(), theme.title())),
        Line::default(),
        row("When", entry_when(e)),
        row("Kind", format!("{} {}", e.kind.icon(), e.kind.label())),
        row("Origin", source.label().to_owned()),
    ];
    if let Some(g) = &e.google {
        lines.push(row("Calendar", g.calendar_id.clone()));
        lines.push(row("Sync", state_label(e).to_owned()));
        if !g.editable {
            lines.push(row("", "invitation or special event: read-only".to_owned()));
        }
    }
    if let Some(source) = e.date_source {
        lines.push(row(
            "Date",
            match source {
                sentri_core::calendar::DateSource::Confirmed => "published by the source",
                sentri_core::calendar::DateSource::User => "entered by you (not official)",
            }
            .to_owned(),
        ));
    }
    if let Some(location) = &e.location {
        lines.push(row("Where", location.clone()));
    }
    if let Some(link) = e.google.as_ref().and_then(|g| g.html_link.clone()) {
        lines.push(row("Link", link));
    }
    if let Some(notes) = &e.notes {
        lines.push(Line::default());
        for line in notes.lines().take(8) {
            lines.push(Line::from(Span::raw(line.to_owned())));
        }
    }
    let mut actions = vec!["Esc close", "x delete"];
    if !e.read_only() {
        actions.insert(1, "p publish to Google");
    }
    if e.google
        .as_ref()
        .and_then(|g| g.html_link.as_ref())
        .is_some()
    {
        actions.push("o open in browser");
    }
    if e.google.is_some() {
        actions.push("u keep only here");
    }
    if e.sync_state == SyncState::Conflict {
        actions.insert(1, "r resolve conflict");
    }
    if e.opportunity_id.is_some() {
        actions.push("i opportunity");
    }
    let popup = super::widgets::centered(area, 76, u16::try_from(lines.len() + 4).unwrap_or(20));
    frame.render_widget(ratatui::widgets::Clear, popup);
    let block = panel(theme, "Entry", true).title_bottom(Line::from(Span::styled(
        format!(" {} ", actions.join(" · ")),
        theme.muted(),
    )));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(ratatui::widgets::Wrap { trim: false })
            .block(block),
        popup,
    );
}

fn confirm(frame: &mut Frame, area: Rect, theme: &Theme, title: &str, lines: Vec<Line<'_>>) {
    let popup = super::widgets::centered(area, 72, u16::try_from(lines.len() + 2).unwrap_or(6));
    frame.render_widget(ratatui::widgets::Clear, popup);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(ratatui::widgets::Wrap { trim: false })
            .block(panel(theme, title, true)),
        popup,
    );
}

fn show_field(fields: &sentri_core::calendar::EventFields, field: Field) -> String {
    let at = |t: chrono::DateTime<Utc>| {
        if fields.all_day {
            t.format("%a %d %b %Y").to_string()
        } else {
            t.with_timezone(&Local).format("%a %d %b %H:%M").to_string()
        }
    };
    let text = match field {
        Field::Title => fields.title.clone(),
        Field::Description => fields.description.clone().unwrap_or_else(|| "—".into()),
        Field::Location => fields.location.clone().unwrap_or_else(|| "—".into()),
        Field::Start => at(fields.starts_at),
        Field::End => fields.ends_at.map_or_else(|| "—".into(), at),
        Field::AllDay => if fields.all_day { "yes" } else { "no" }.into(),
        Field::TimeZone => fields.time_zone.clone().unwrap_or_else(|| "local".into()),
    };
    text.lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(40)
        .collect()
}

fn conflict(frame: &mut Frame, area: Rect, choice: &ConflictChoice, theme: &Theme) {
    let mine = choice.entry.fields();
    let mut lines = vec![
        Line::from(Span::styled(choice.entry.title.clone(), theme.title())),
        Line::from(Span::styled(
            "Changed here and in Google Calendar. Choose a version per field:",
            theme.muted(),
        )),
        Line::default(),
    ];
    for (i, (field, google)) in choice.fields.iter().enumerate() {
        let selected = i == choice.cursor;
        let pick = |on: bool| {
            if on {
                Style::new().fg(theme.p.green).add_modifier(Modifier::BOLD)
            } else {
                theme.muted()
            }
        };
        lines.push(Line::from(vec![
            Span::styled(if selected { "▌" } else { " " }, theme.accent()),
            Span::styled(format!("{:<12}", field.label()), theme.title()),
            Span::styled(
                format!("◉ here: {:<40}", show_field(&mine, *field)),
                pick(!google),
            ),
            Span::raw("  "),
            Span::styled(
                format!("◉ Google: {}", show_field(&choice.remote, *field)),
                pick(*google),
            ),
        ]));
    }
    lines.push(Line::default());
    lines.push(Line::from(Span::styled(
        "j/k field · Space switch · g all Google · m all mine · Enter apply here · Esc later",
        theme.muted(),
    )));
    lines.push(Line::from(Span::styled(
        "Nothing is sent to Google now; publish (p) afterwards if your version should win.",
        theme.muted(),
    )));
    let popup = super::widgets::centered(area, 120, u16::try_from(lines.len() + 2).unwrap_or(12));
    frame.render_widget(ratatui::widgets::Clear, popup);
    frame.render_widget(
        Paragraph::new(lines).block(panel(theme, "Conflict", true)),
        popup,
    );
}

fn draw_dialog(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    match &c.dialog {
        None => {}
        Some(Dialog::Conflict(choice)) => conflict(frame, area, choice, theme),
        Some(Dialog::Detail(e)) => detail(frame, area, e, theme),
        Some(Dialog::Publish(e)) => {
            let what = match e.sync_state {
                SyncState::Modified => {
                    "Send your changes to Google Calendar? Its title, \
                     description, location and times there are replaced."
                }
                SyncState::RemoteDeleted => "It was deleted in Google. Create it there again?",
                _ => "Create this event in your Google Calendar?",
            };
            let calendar = c
                .google
                .as_ref()
                .map_or("primary", |g| g.calendar_id.as_str());
            confirm(
                frame,
                area,
                theme,
                "Publish to Google Calendar",
                vec![
                    Line::from(Span::styled(e.title.clone(), theme.title())),
                    Line::from(entry_when(e)),
                    Line::from(format!("Calendar: {calendar} · guests are not notified")),
                    Line::default(),
                    Line::from(Span::styled(what, theme.warn())),
                    Line::from(Span::styled(
                        "y = publish · any other key = cancel",
                        theme.muted(),
                    )),
                ],
            );
        }
        Some(Dialog::Delete(e)) if e.in_google() => {
            let mut lines = vec![
                Line::from(Span::styled(e.title.clone(), theme.title())),
                Line::from(entry_when(e)),
                Line::default(),
                Line::from("l = delete only in SENTRI (it stays in Google Calendar)"),
            ];
            if e.read_only() {
                lines.push(Line::from(Span::styled(
                    "Organized by someone else: SENTRI never deletes it in Google.",
                    theme.muted(),
                )));
            } else {
                lines.push(Line::from(Span::styled(
                    "G = DELETE FROM GOOGLE CALENDAR too",
                    theme.warn(),
                )));
            }
            lines.push(Line::from(Span::styled(
                "any other key = cancel",
                theme.muted(),
            )));
            confirm(frame, area, theme, "Delete", lines);
        }
        Some(Dialog::Delete(e)) => confirm(
            frame,
            area,
            theme,
            "Delete",
            vec![
                Line::from(Span::styled(e.title.clone(), theme.title())),
                Line::from(Span::styled(
                    "Delete this SENTRI entry? y = delete · any other key = cancel",
                    theme.warn(),
                )),
            ],
        ),
    }
}

fn draw_input(frame: &mut Frame, area: Rect, c: &CalendarState, theme: &Theme) {
    let (title, input) = match &c.input {
        Some(CalInput::New(i)) => ("New entry", i),
        Some(CalInput::Edit(_, i)) => ("Edit entry", i),
        None => {
            draw_dialog(frame, area, c, theme);
            return;
        }
    };
    let popup = super::widgets::centered(area, 70, 5);
    frame.render_widget(ratatui::widgets::Clear, popup);
    let block = panel(theme, title, true);
    let inner = block.inner(popup);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(vec![
                Span::styled("› ", theme.accent()),
                Span::raw(input.value()),
            ]),
            Line::from(Span::styled(
                format!(
                    "On {} · e.g. \"18:00-20:00 Rust meetup\" or \"remind Send CV\"",
                    c.cursor.format("%d %b")
                ),
                theme.muted(),
            )),
        ])
        .block(block),
        popup,
    );
    let x = inner.x + 2 + u16::try_from(input.cursor()).unwrap_or(0);
    frame.set_cursor_position(Position::new(
        x.min(inner.right().saturating_sub(1)),
        inner.y,
    ));
}
