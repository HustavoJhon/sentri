//! The filter panel: groups on the left, options of the chosen group on the
//! right, drawn over the right edge of the screen only while it is open.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::widgets::panel;
use crate::state::State;
use crate::state::filters::{FilterPanel, Group, active_in};
use crate::theme::Theme;

const WIDTH: u16 = 50;
const GROUPS_WIDTH: u16 = 15;

pub fn render(frame: &mut Frame, area: Rect, state: &State, p: &FilterPanel, theme: &Theme) {
    let width = WIDTH.min(area.width);
    let height = 16.min(area.height.saturating_sub(2));
    // Right edge, below the header: the list stays visible on the left.
    let popup = Rect::new(
        area.right().saturating_sub(width),
        area.y + 1,
        width,
        height,
    );
    let block = panel(theme, "Filters", true);
    let inner = block.inner(popup);
    frame.render_widget(Clear, popup);
    frame.render_widget(block, popup);
    let [body, footer] = Layout::vertical([Constraint::Min(0), Constraint::Length(2)]).areas(inner);
    let [groups, options] =
        Layout::horizontal([Constraint::Length(GROUPS_WIDTH), Constraint::Min(0)]).areas(body);

    let q = &state.query;
    let group_lines: Vec<Line> = Group::ALL
        .iter()
        .enumerate()
        .map(|(i, g)| {
            let count = active_in(*g, q);
            let text = if count > 0 {
                format!("{} ({count})", g.label())
            } else {
                g.label().to_owned()
            };
            let style = if i == p.group {
                theme.selected()
            } else if count > 0 {
                theme.warn()
            } else {
                theme.muted()
            };
            Line::from(Span::styled(format!(" {text:<13}"), style))
        })
        .collect();
    frame.render_widget(Paragraph::new(group_lines), groups);

    let rows = p.rows(q, &state.filter_context());
    let visible = usize::from(options.height.max(1));
    let offset = p.row.saturating_sub(visible - 1);
    let single = p.group().single();
    let option_lines: Vec<Line> = rows
        .iter()
        .enumerate()
        .skip(offset)
        .take(visible)
        .map(|(i, row)| {
            let mark = match (single, row.on) {
                (true, true) => "(•)",
                (true, false) => "( )",
                (false, true) => "[x]",
                (false, false) => "[ ]",
            };
            let style = if i == p.row {
                theme.selected()
            } else if row.on {
                theme.accent()
            } else {
                theme.base()
            };
            Line::from(Span::styled(format!(" {mark} {}", row.label), style))
        })
        .collect();
    frame.render_widget(Paragraph::new(option_lines), options);

    let results = if state.loading || state.debounce.pending {
        "…".to_owned()
    } else {
        format!("{} results", state.total)
    };
    let first = if let Some(input) = &p.custom {
        let prompt = prompt(p.typing);
        let line = Line::from(vec![
            Span::styled(prompt, theme.accent()),
            Span::raw(input.value()),
        ]);
        let x = footer.x
            + u16::try_from(prompt.chars().count()).unwrap_or(0)
            + u16::try_from(input.cursor()).unwrap_or(u16::MAX);
        frame.set_cursor_position(Position::new(
            x.min(footer.right().saturating_sub(1)),
            footer.y,
        ));
        line
    } else if let Some(error) = &p.error {
        Line::from(Span::styled(format!(" {error}"), theme.bad()))
    } else {
        Line::from(Span::styled(format!(" {results}"), theme.good()))
    };
    let keys = Line::from(vec![
        Span::styled(" space ", theme.key()),
        Span::styled(" pick ", theme.muted()),
        Span::styled(" c ", theme.key()),
        Span::styled(" clear ", theme.muted()),
        Span::styled(" C ", theme.key()),
        Span::styled(" all ", theme.muted()),
        Span::styled(" esc ", theme.key()),
    ]);
    frame.render_widget(Paragraph::new(vec![first, keys]), footer);
}

/// Label of the panel's input line.
const fn prompt(typing: crate::state::filters::Typing) -> &'static str {
    match typing {
        crate::state::filters::Typing::Dates => " from to › ",
        crate::state::filters::Typing::Technology => " technology › ",
    }
}
