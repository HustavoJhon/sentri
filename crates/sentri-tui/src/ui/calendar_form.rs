//! The event form, drawn over any section.

use ratatui::Frame;
use ratatui::layout::Position;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::widgets::{centered, panel};
use crate::state::calendar_form::{EventFormState, GOOGLE, LABELS, Target};
use crate::theme::Theme;

const LABEL: u16 = 13;

/// Hints under each field: formats, and what is optional.
const HINTS: [&str; 8] = [
    "",
    "YYYY-MM-DD",
    "HH:MM · empty = all day",
    "HH:MM · optional",
    "YYYY-MM-DD · last day, when it ends another day",
    "IANA, e.g. America/Lima · empty = yours",
    "optional",
    "optional",
];

/// The tail of `text` that fits in `width`, keeping the cursor visible.
fn visible(text: &str, cursor: usize, width: usize) -> (String, usize) {
    let skip = cursor.saturating_sub(width.saturating_sub(1));
    (text.chars().skip(skip).take(width).collect(), cursor - skip)
}

pub fn render(frame: &mut Frame, form: &EventFormState, zone: Option<&str>, theme: &Theme) {
    let title = match form.target {
        Target::New => "New event",
        Target::Edit(_) => "Edit event",
        Target::Opportunity(_) => "Add to calendar",
    };
    let popup = centered(frame.area(), 86, 24);
    frame.render_widget(Clear, popup);
    let block = panel(theme, title, true);
    let inner = block.inner(popup);
    let width = usize::from(inner.width.saturating_sub(LABEL + 1));
    let mut lines = Vec::new();
    let mut cursor = None;
    for (i, label) in LABELS.iter().enumerate() {
        let focused = form.focus == i;
        let input = &form.inputs[i];
        let (text, at) = visible(&input.value(), input.cursor(), width);
        if focused {
            cursor = Some((u16::try_from(lines.len()).unwrap_or(0), at));
        }
        let label_style = if focused {
            theme.accent()
        } else {
            theme.muted()
        };
        let mut spans = vec![
            Span::styled(
                format!("{label:<width$}", width = usize::from(LABEL)),
                label_style,
            ),
            Span::styled(text, if focused { theme.title() } else { Style::new() }),
        ];
        if input.is_empty() && !HINTS[i].is_empty() {
            let hint = if i == 5 {
                zone.map_or_else(|| HINTS[i].to_owned(), |z| format!("{} ({z})", HINTS[i]))
            } else {
                HINTS[i].to_owned()
            };
            spans.push(Span::styled(
                hint,
                theme.muted().add_modifier(Modifier::ITALIC),
            ));
        }
        lines.push(Line::from(spans));
    }
    footer(&mut lines, form, theme);
    frame.render_widget(Paragraph::new(lines).block(block), popup);
    if let Some((row, col)) = cursor.filter(|_| !form.confirming) {
        let x = inner.x + LABEL + u16::try_from(col).unwrap_or(0);
        frame.set_cursor_position(Position::new(
            x.min(inner.right().saturating_sub(1)),
            inner.y + row,
        ));
    }
}

/// The Google switch, notes, error and keys under the fields.
fn footer(lines: &mut Vec<Line<'_>>, form: &EventFormState, theme: &Theme) {
    lines.push(Line::default());
    if form.can_google {
        let focused = form.focus == GOOGLE;
        let mark = if form.google { "[x]" } else { "[ ]" };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<width$}", "Google", width = usize::from(LABEL)),
                if focused {
                    theme.accent()
                } else {
                    theme.muted()
                },
            ),
            Span::styled(
                if matches!(form.target, Target::Edit(_)) {
                    format!("{mark} send the changes to Google Calendar (asks again)")
                } else {
                    format!("{mark} also in Google Calendar (asks again; guests are not notified)")
                },
                if focused { theme.title() } else { Style::new() },
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            match form.target {
                Target::Edit(_) => "Saved here; p publishes it to Google afterwards.",
                _ => "Saved in SENTRI only (Google Calendar is not connected).",
            },
            theme.muted(),
        )));
    }
    if let Some(note) = &form.date_note {
        lines.push(Line::from(Span::styled(note.clone(), theme.muted())));
    }
    if matches!(form.target, Target::Opportunity(_)) {
        lines.push(Line::from(Span::styled(
            "Adding it to your calendar does not register or apply you.",
            theme.muted(),
        )));
    }
    lines.push(Line::default());
    if let Some(error) = &form.error {
        lines.push(Line::from(Span::styled(format!("✗ {error}"), theme.bad())));
    }
    if form.confirming {
        let question = if matches!(form.target, Target::Edit(_)) {
            "Send these changes to Google Calendar? y = here and in Google · n = only here · Esc = back"
        } else {
            "Create it in Google Calendar too? y = here and in Google · n = only here · Esc = back"
        };
        lines.push(Line::from(Span::styled(question, theme.warn())));
    } else {
        lines.push(Line::from(Span::styled(
            "Tab/↑↓ field · Space switch · Enter save · Esc cancel",
            theme.muted(),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::visible;

    #[test]
    fn long_values_scroll_to_the_cursor() {
        assert_eq!(visible("abcdef", 6, 4), ("def".into(), 3));
        assert_eq!(visible("abc", 1, 10), ("abc".into(), 1));
    }
}
