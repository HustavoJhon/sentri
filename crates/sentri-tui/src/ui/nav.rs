//! Section navigation: the sidebar and, on narrow terminals, the rail.
//!
//! Sections come in groups. Headings and the space between groups appear
//! only when every section still fits; shorter terminals get a plain list.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use sentri_core::{Category, FeedView};

use super::{fit, profile};
use crate::state::{Focus, Section, State};
use crate::theme::Theme;

pub const SIDEBAR_WIDTH: u16 = 26;
pub const RAIL_WIDTH: u16 = 7;

/// Top and bottom border.
const BORDERS: usize = 2;
/// Columns of an icon and the space after it; ⚡ takes two.
const ICON_COLUMNS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    Gap,
    Heading(&'static str),
    Section(usize),
}

/// How much the groups are told apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grouping {
    Plain,
    Headings,
    Spaced,
}

fn rows(grouping: Grouping) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut group = None;
    for (i, section) in Section::ALL.iter().enumerate() {
        if section.group() != group {
            group = section.group();
            if let Some(name) = group
                && grouping != Grouping::Plain
            {
                if grouping == Grouping::Spaced {
                    rows.push(Row::Gap);
                }
                rows.push(Row::Heading(name));
            }
        }
        rows.push(Row::Section(i));
    }
    rows
}

/// The rows of the menu and the height of the profile card below it.
fn arrange(height: u16) -> (Vec<Row>, u16) {
    let height = usize::from(height);
    for (grouping, card) in [
        (Grouping::Spaced, profile::FULL_HEIGHT),
        (Grouping::Headings, profile::FULL_HEIGHT),
        (Grouping::Spaced, profile::COMPACT_HEIGHT),
        (Grouping::Headings, profile::COMPACT_HEIGHT),
        (Grouping::Plain, profile::COMPACT_HEIGHT),
        (Grouping::Headings, 0),
    ] {
        let rows = rows(grouping);
        if rows.len() + BORDERS + usize::from(card) <= height {
            return (rows, card);
        }
    }
    (rows(Grouping::Plain), 0)
}

/// Color of a section's icon: the one its items have in the lists.
const fn color(theme: &Theme, section: Section) -> Color {
    let p = &theme.p;
    match section {
        Section::Dashboard => p.orange,
        Section::Calendar => p.aqua,
        Section::GitHub => p.purple,
        Section::Sources => p.blue,
        Section::Settings => p.fg4,
        Section::Feed(view) => match view {
            FeedView::News => p.blue,
            FeedView::Jobs => theme.category_color(Category::Job),
            FeedView::Courses => theme.category_color(Category::Course),
            FeedView::Events => theme.category_color(Category::Event),
            FeedView::Hackathons => theme.category_color(Category::Hackathon),
            FeedView::Scholarships => theme.category_color(Category::Scholarship),
            FeedView::Volunteering => theme.category_color(Category::Volunteering),
            FeedView::OpenSource => theme.category_color(Category::OpenSource),
            FeedView::Communities => theme.category_color(Category::Community),
            FeedView::CallForSpeakers => theme.category_color(Category::CallForSpeakers),
            FeedView::Recommended | FeedView::Applied => p.green,
            FeedView::Discover | FeedView::Saved => p.yellow,
            FeedView::Liked => p.red,
            FeedView::Travel => p.aqua,
            _ => p.fg4,
        },
    }
}

/// The icon of `section` in its color.
pub fn icon(theme: &Theme, section: Section) -> Span<'static> {
    Span::styled(section.icon(), Style::new().fg(color(theme, section)))
}

/// Key shown next to section `i` (1…9, then 0).
fn section_key(i: usize) -> String {
    match i {
        0..=8 => format!("{}", i + 1),
        9 => "0".into(),
        _ => " ".into(),
    }
}

fn unsaved(state: &State, section: Section) -> bool {
    section == Section::Settings && state.settings.is_dirty()
}

/// Items in `section`; `None` when it does not count or is not known yet.
fn count(state: &State, section: Section) -> Option<usize> {
    let view = section.view()?;
    let counts = &state.overview.counts;
    counts.iter().find(|(v, _)| *v == view).map(|(_, n)| *n)
}

fn bar(theme: &Theme, selected: bool) -> Span<'static> {
    if selected {
        Span::styled("▌", Style::new().fg(theme.p.orange))
    } else {
        Span::raw(" ")
    }
}

fn section_line(state: &State, theme: &Theme, i: usize, width: usize) -> Line<'static> {
    let section = Section::ALL[i];
    let selected = i == state.section;
    let items = count(state, section);
    let unsaved = unsaved(state, section);
    // Unsaved settings stay marked wherever you are.
    let badge = if unsaved {
        "●".to_owned()
    } else {
        match items {
            None | Some(0) => String::new(),
            Some(n) if n > 999 => "999+".to_owned(),
            Some(n) => n.to_string(),
        }
    };
    let label_style = if selected {
        theme.title()
    } else if items == Some(0) {
        theme.muted()
    } else {
        Style::new().fg(theme.p.fg)
    };
    let badge_style = if selected || unsaved {
        theme.warn()
    } else {
        theme.dim()
    };
    let icon = icon(theme, section);
    let pad = ICON_COLUMNS.saturating_sub(icon.width());
    // Bar, key, space and icon before; one column of margin after.
    let room = width.saturating_sub(3 + ICON_COLUMNS + 1);
    let badge_width = badge.chars().count();
    let label = fit(
        section.label(),
        room.saturating_sub(badge_width + usize::from(badge_width > 0)),
    );
    let gap = room.saturating_sub(label.chars().count() + badge_width);
    let line = Line::from(vec![
        bar(theme, selected),
        Span::styled(format!("{} ", section_key(i)), theme.muted()),
        icon,
        Span::raw(" ".repeat(pad)),
        Span::styled(label, label_style),
        Span::raw(" ".repeat(gap)),
        Span::styled(badge, badge_style),
        Span::raw(" "),
    ]);
    if selected {
        line.style(Style::new().bg(theme.p.bg1))
    } else {
        line
    }
}

fn heading_line(theme: &Theme, name: &str, width: usize) -> Line<'static> {
    let rule = width.saturating_sub(name.chars().count() + 3);
    Line::from(vec![
        Span::raw(" "),
        Span::styled(name.to_owned(), theme.muted().add_modifier(Modifier::BOLD)),
        Span::raw(" "),
        Span::styled("─".repeat(rule), Style::new().fg(theme.p.bg2)),
    ])
}

/// Draws the rows in a panel, scrolled so the current section shows, and
/// records which section each screen row belongs to, for the mouse.
fn draw_rows(
    frame: &mut Frame,
    area: Rect,
    state: &mut State,
    theme: &Theme,
    rows: &[Row],
    line: impl Fn(&State, Row, usize) -> Line<'static>,
) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme.border(state.focus == Focus::Sidebar))
        .style(theme.panel());
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let height = usize::from(inner.height);
    let current = rows
        .iter()
        .position(|r| *r == Row::Section(state.section))
        .unwrap_or(0);
    let offset = (current + 1).saturating_sub(height);
    let visible = &rows[offset..rows.len().min(offset + height)];
    let lines: Vec<Line> = visible
        .iter()
        .map(|row| line(state, *row, usize::from(inner.width)))
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
    state.hit.sidebar = area;
    state.hit.sidebar_rows = visible
        .iter()
        .map(|row| match row {
            Row::Section(i) => Some(*i),
            Row::Gap | Row::Heading(_) => None,
        })
        .collect();
}

pub fn draw_sidebar(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme) {
    let (rows, card) = arrange(area.height);
    let [nav, profile] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(card)]).areas(area);
    draw_rows(
        frame,
        nav,
        state,
        theme,
        &rows,
        |state, row, width| match row {
            Row::Gap => Line::default(),
            Row::Heading(name) => heading_line(theme, name, width),
            Row::Section(i) => section_line(state, theme, i, width),
        },
    );
    if card > 0 {
        profile::render(frame, profile, state, theme);
    }
}

/// Narrow sidebar: section key and icon only, a rule between groups.
pub fn draw_rail(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme) {
    let mut listed = rows(Grouping::Headings);
    if listed.len() + BORDERS > usize::from(area.height) {
        listed = rows(Grouping::Plain);
    }
    draw_rows(frame, area, state, theme, &listed, |state, row, width| {
        let Row::Section(i) = row else {
            return Line::styled("─".repeat(width), Style::new().fg(theme.p.bg2));
        };
        let selected = i == state.section;
        let mut icon = icon(theme, Section::ALL[i]);
        if unsaved(state, Section::ALL[i]) {
            icon.style = theme.warn();
        }
        let line = Line::from(vec![
            bar(theme, selected),
            Span::styled(format!("{} ", section_key(i)), theme.muted()),
            icon,
        ]);
        if selected {
            line.style(Style::new().bg(theme.p.bg1))
        } else {
            line
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_show_only_when_every_section_fits() {
        for height in 24..80 {
            let (rows, card) = arrange(height);
            assert!(
                rows.len() + BORDERS + usize::from(card) <= usize::from(height),
                "{height}"
            );
            let sections = rows.iter().filter(|r| matches!(r, Row::Section(_)));
            assert_eq!(sections.count(), Section::ALL.len(), "{height}");
        }
        assert!(arrange(80).0.contains(&Row::Heading("Opportunities")));
        assert!(arrange(80).0.contains(&Row::Gap));
        assert_eq!(arrange(20), (rows(Grouping::Plain), 0));
    }

    #[test]
    fn each_group_has_one_heading() {
        let headings: Vec<_> = rows(Grouping::Headings)
            .into_iter()
            .filter(|r| matches!(r, Row::Heading(_)))
            .collect();
        assert_eq!(
            headings,
            ["Opportunities", "For you", "Workspace"].map(Row::Heading)
        );
    }
}
