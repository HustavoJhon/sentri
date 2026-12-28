//! Frame composition and responsive layout.
//!
//! - ≥ 110 columns: sidebar · feed · details
//! - ≥ 80 columns: sidebar · feed (details replace the feed when opened)
//! - narrower: feed only (Tab switches sections)

mod ascii;
mod calendar;
mod calendar_form;
mod card;
mod charts;
mod dashboard;
mod detail;
mod editor;
mod feed;
mod filters;
mod github;
mod github_explore;
mod github_oss;
mod highlight;
mod history;
pub mod image;
mod onboarding;
mod popups;
mod profile;
mod settings;
mod sources;
mod startup;
mod widgets;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, List, ListItem, ListState, Paragraph};
use sentri_core::{PriceFilter, SortOrder};

use sentri_app::keys::KeyAction;

use crate::state::{Focus, Level, Section, State};
use crate::theme::Theme;
use widgets::panel;

const SIDEBAR_WIDTH: u16 = 24;
const WIDE: u16 = 110;
const MEDIUM: u16 = 80;
/// Below `MEDIUM`, a rail of section keys and icons keeps navigation
/// visible down to this width.
const NARROW: u16 = 60;
const RAIL_WIDTH: u16 = 7;

/// Draws the whole interface.
pub fn draw(frame: &mut Frame, state: &mut State, theme: &Theme) {
    if state.splash_visible()
        && let Some(s) = &state.startup
    {
        startup::render(frame, s, theme);
        return;
    }
    if let Some(wizard) = &state.onboarding {
        let unicode = state
            .startup
            .as_ref()
            .map_or(!state.ui.ascii_icons, |s| s.unicode);
        onboarding::render(frame, wizard, unicode, state.motion(), theme);
        return;
    }
    let area = frame.area();
    frame.render_widget(Block::new().style(theme.base()), area);
    let [header, body, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);
    draw_header(frame, header, state, theme);
    draw_body(frame, body, state, theme);
    draw_status(frame, status, state, theme);
    popups::render(frame, state, theme);
    if let crate::state::Mode::Editor(editor) = &state.mode {
        editor::render(frame, editor, theme);
    }
    if let Some(form) = &state.calendar.form {
        calendar_form::render(frame, form, state.calendar.zone.as_deref(), theme);
    }
    widgets::normalize_widths(frame.buffer_mut());
    if state.ui.ascii_icons {
        ascii::asciify(frame.buffer_mut());
    }
}

fn draw_header(frame: &mut Frame, area: Rect, state: &State, theme: &Theme) {
    let s = &state.overview.stats;
    let mut spans = vec![
        Span::styled(" ◉ SENTRI ", theme.badge(theme.p.orange)),
        Span::styled(format!("  {}", state.current().label()), theme.title()),
    ];
    if let Some(text) = &state.query.text {
        spans.push(Span::styled(format!("  /{text}"), theme.accent()));
    }
    for chip in active_filters(state) {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(format!("[{chip}]"), theme.warn()));
    }
    if let Some(progress) = &state.collecting {
        spans.push(Span::styled(
            format!("  ⟳ {}", progress.label()),
            theme.warn(),
        ));
    } else if state.loading {
        spans.push(Span::styled("  ⟳", theme.dim()));
    }
    let right = Line::from(vec![
        Span::styled(format!("✦ {} new ", s.new_since), theme.good()),
        Span::styled(format!("★ {} ", s.saved), theme.warn()),
        Span::styled(
            format!("⏳ {} ", s.upcoming_deadlines),
            Style::new().fg(theme.p.orange),
        ),
    ])
    .right_aligned();
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
    if area.width >= MEDIUM {
        frame.render_widget(Paragraph::new(right), area);
    }
}

/// The search being typed, where the status bar was: results stay in view.
fn draw_search_bar(
    frame: &mut Frame,
    area: Rect,
    state: &State,
    input: &crate::input::LineInput,
    theme: &Theme,
) {
    let scope = match state.effective_query().view {
        sentri_core::FeedView::All => "everywhere".to_owned(),
        view => format!("in {}", view.label()),
    };
    let count = if state.loading || state.debounce.pending {
        "…".to_owned()
    } else {
        format!("{} results", state.total)
    };
    let right = Line::from(vec![
        Span::styled(format!("{count} {scope} "), theme.good()),
        Span::styled(" ⏎ ", theme.key()),
        Span::styled(" keep ", theme.muted()),
        Span::styled(" esc ", theme.key()),
        Span::styled(" undo ", theme.muted()),
    ])
    .right_aligned();
    let line = Line::from(vec![
        Span::styled(" / ", theme.accent()),
        Span::styled(input.value(), theme.title()),
    ]);
    let style = Style::new().bg(theme.p.bg0_h);
    frame.render_widget(Paragraph::new(line).style(style), area);
    if area.width >= MEDIUM {
        frame.render_widget(Paragraph::new(right), area);
    }
    let x = area.x + 3 + u16::try_from(input.cursor()).unwrap_or(u16::MAX);
    frame.set_cursor_position(ratatui::layout::Position::new(
        x.min(area.right().saturating_sub(1)),
        area.y,
    ));
}

/// Most chips shown in the header; the rest are summed up as "+N".
const MAX_CHIPS: usize = 3;

fn active_filters(state: &State) -> Vec<String> {
    let mut chips = all_filters(state);
    if chips.len() > MAX_CHIPS {
        let rest = chips.len() - (MAX_CHIPS - 1);
        chips.truncate(MAX_CHIPS - 1);
        chips.push(format!("+{rest} · f"));
    }
    chips
}

fn all_filters(state: &State) -> Vec<String> {
    let q = &state.query;
    let mut chips = Vec::new();
    if q.sort != SortOrder::Relevance {
        chips.push(format!("by {}", q.sort.label()));
    }
    if q.price == Some(PriceFilter::Free) {
        chips.push("free".to_owned());
    }
    if q.with_travel {
        chips.push("travel".to_owned());
    }
    if q.only_upcoming {
        chips.push("upcoming".to_owned());
    }
    if q.only_past {
        chips.push("past".to_owned());
    }
    if q.open_to_country {
        chips.push("eligible".to_owned());
    }
    if q.with_certificate {
        chips.push("certificate".to_owned());
    }
    chips.extend(q.technologies.iter().cloned());
    for modality in &q.modalities {
        chips.push(modality.label().to_lowercase());
    }
    if let Some(language) = q.language {
        chips.push(language.label().to_lowercase());
    }
    if q.worldwide {
        chips.push("global".to_owned());
    }
    if let Some(location) = q.location.as_deref().filter(|l| !l.trim().is_empty()) {
        chips.push(location.to_owned());
    }
    chips.extend(q.cities.iter().cloned());
    chips.extend(q.countries.iter().cloned());
    chips.extend(q.regions.iter().map(|r| r.label().to_owned()));
    chips.extend(q.kinds.iter().map(|k| k.label().to_lowercase()));
    chips.extend(q.statuses.iter().map(|s| s.label().to_lowercase()));
    if let Some(date) = q.date {
        chips.push(date.label().to_lowercase());
    }
    chips.extend(q.source_names.iter().cloned());
    chips
}

fn draw_body(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme) {
    let main = if area.width >= MEDIUM && state.ui.show_sidebar {
        let [sidebar, main] =
            Layout::horizontal([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(0)]).areas(area);
        draw_sidebar(frame, sidebar, state, theme);
        main
    } else if area.width >= NARROW && state.ui.show_sidebar {
        let [rail, main] =
            Layout::horizontal([Constraint::Length(RAIL_WIDTH), Constraint::Min(0)]).areas(area);
        draw_rail(frame, rail, state, theme);
        main
    } else {
        state.hit.sidebar = Rect::default();
        area
    };
    match state.current() {
        Section::Dashboard => dashboard::render(frame, main, state, theme),
        Section::Sources => sources::render(frame, main, state, theme),
        Section::GitHub => github::render(frame, main, state, theme),
        Section::Settings => settings::render(frame, main, state, theme),
        Section::Calendar if state.detail_open => detail::render(frame, main, state, theme),
        Section::Calendar => calendar::render(frame, main, &state.calendar, theme),
        Section::Feed(sentri_core::FeedView::History) if !state.detail_open => {
            history::render(frame, main, state, theme);
        }
        Section::Feed(view) => draw_feed(frame, main, state, theme, view.label()),
    }
}

fn draw_feed(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme, title: &str) {
    let side_by_side = frame.area().width >= WIDE && state.ui.show_details;
    state.hit.detail_visible = side_by_side || state.detail_open;
    if side_by_side {
        let feed_width = state.ui.feed_width.clamp(30, 80);
        let [list, detail] = Layout::horizontal([
            Constraint::Percentage(feed_width),
            Constraint::Percentage(100 - feed_width),
        ])
        .areas(area);
        feed::render(frame, list, state, theme, title);
        detail::render(frame, detail, state, theme);
    } else if state.detail_open {
        detail::render(frame, area, state, theme);
    } else {
        feed::render(frame, area, state, theme, title);
    }
}

/// `text` cut to `width` characters with an ellipsis.
fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Key shown next to section `i` (1…9, then 0).
fn section_key(i: usize) -> String {
    match i {
        0..=8 => format!("{}", i + 1),
        9 => "0".into(),
        _ => " ".into(),
    }
}

/// Narrow sidebar: section key and icon only, current section highlighted.
fn draw_rail(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme) {
    let items: Vec<ListItem> = Section::ALL
        .iter()
        .enumerate()
        .map(|(i, section)| {
            let unsaved = *section == Section::Settings && state.settings.is_dirty();
            let icon_style = if unsaved {
                theme.warn()
            } else {
                Style::new().fg(theme.p.aqua)
            };
            ListItem::new(Line::from(vec![
                Span::styled(section_key(i), theme.muted()),
                Span::styled(section.icon(), icon_style),
            ]))
        })
        .collect();
    let list = List::new(items)
        .block(panel(theme, "", state.focus == Focus::Sidebar))
        .highlight_style(
            Style::new()
                .fg(theme.p.yellow)
                .bg(theme.p.bg1)
                .add_modifier(Modifier::BOLD),
        );
    let mut list_state = ListState::default().with_selected(Some(state.section));
    frame.render_stateful_widget(list, area, &mut list_state);
    state.hit.sidebar = area;
}

fn draw_sidebar(frame: &mut Frame, area: Rect, state: &mut State, theme: &Theme) {
    let items: Vec<ListItem> = Section::ALL
        .iter()
        .enumerate()
        .map(|(i, section)| {
            let key = section_key(i);
            let count = match section {
                Section::Feed(view) => state
                    .overview
                    .counts
                    .iter()
                    .find(|(v, _)| v == view)
                    .map(|(_, n)| *n)
                    .filter(|n| *n > 0),
                _ => None,
            };
            let mut count = count.map(|n| {
                if n > 999 {
                    "999+".to_owned()
                } else {
                    n.to_string()
                }
            });
            // Unsaved settings stay marked wherever you are.
            let unsaved = *section == Section::Settings && state.settings.is_dirty();
            if unsaved {
                count = Some("●".to_owned());
            }
            // Room after "1 ◆ " inside the bordered, padded panel; some
            // icons (⚡) take two columns.
            let icon_width = Span::raw(section.icon()).width();
            let room = usize::from(SIDEBAR_WIDTH.saturating_sub(4 + 3)).saturating_sub(icon_width);
            let count_width = count.as_ref().map_or(0, |c| c.chars().count() + 1);
            let label = fit(section.label(), room.saturating_sub(count_width));
            let gap = room.saturating_sub(label.chars().count() + count_width);
            let mut spans = vec![
                Span::styled(format!("{key} "), theme.muted()),
                Span::styled(
                    format!("{} ", section.icon()),
                    Style::new().fg(theme.p.aqua),
                ),
                Span::raw(label),
            ];
            if let Some(count) = count {
                spans.push(Span::raw(" ".repeat(gap + 1)));
                spans.push(Span::styled(
                    count,
                    if unsaved { theme.warn() } else { theme.muted() },
                ));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    let list = List::new(items)
        .block(panel(theme, "", state.focus == Focus::Sidebar))
        .highlight_style(
            Style::new()
                .fg(theme.p.yellow)
                .bg(theme.p.bg1)
                .add_modifier(Modifier::BOLD),
        );
    // Sections need 23 rows; the profile card takes what is left.
    let profile_height = match area.height {
        34.. => profile::FULL_HEIGHT,
        28.. => profile::COMPACT_HEIGHT,
        _ => 0,
    };
    let [nav, profile] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(profile_height)]).areas(area);
    let mut list_state = ListState::default().with_selected(Some(state.section));
    frame.render_stateful_widget(list, nav, &mut list_state);
    state.hit.sidebar = nav;
    if profile_height > 0 {
        profile::render(frame, profile, state, theme);
    }
}

/// Key currently bound to `action` (custom shortcuts included).
pub(super) fn key_of(state: &State, action: KeyAction) -> String {
    state
        .keymap
        .iter()
        .find(|(_, a)| **a == action)
        .map_or_else(
            || action.default_key().to_owned(),
            |(spec, _)| spec.to_string(),
        )
}

fn explore_hints(state: &State) -> Vec<(String, &'static str)> {
    let mut keys = vec![("t".to_owned(), "tab"), ("j/k".to_owned(), "move")];
    keys.extend(
        [
            (KeyAction::Filters, "list"),
            (KeyAction::Open, "open"),
            (KeyAction::Save, "follow"),
            (KeyAction::Dismiss, "hide"),
            (KeyAction::Search, "search"),
            (KeyAction::Reload, "sync"),
        ]
        .into_iter()
        .map(|(a, w)| (key_of(state, a), w)),
    );
    keys
}

/// Status bar hints for the current section.
fn hints(state: &State) -> Vec<(String, &'static str)> {
    let fixed = |pairs: &[(&str, &'static str)]| -> Vec<(String, &'static str)> {
        pairs.iter().map(|(k, w)| ((*k).to_owned(), *w)).collect()
    };
    let mut hints = match state.current() {
        Section::Sources => fixed(&[
            ("+", "add"),
            ("e", "edit"),
            ("space", "on/off"),
            ("u", "refresh"),
            ("x", "delete"),
        ]),
        Section::Calendar => fixed(&[
            ("h/l", "day"),
            ("</>", "period"),
            ("v", "view"),
            ("t", "today"),
            ("+", "new"),
        ]),
        Section::Settings => fixed(&[("Enter", "edit"), ("ctrl-s", "save")]),
        Section::GitHub if state.github.tab == crate::state::github::Tab::Explore => {
            explore_hints(state)
        }
        Section::GitHub if !state.github.tab.my_projects() => {
            let projects = state.github.tab == crate::state::github::Tab::OpenSource;
            let mut keys = fixed(&[("t", "tab"), ("j/k", "move")]);
            keys.extend(
                [
                    (KeyAction::Reload, "sync"),
                    (KeyAction::Save, if projects { "follow" } else { "save" }),
                    (
                        KeyAction::Dismiss,
                        if projects { "ignore" } else { "dismiss" },
                    ),
                    (KeyAction::Edit, "note"),
                    (KeyAction::Filters, "preset"),
                    (KeyAction::Search, "search"),
                    (KeyAction::Sort, "sort"),
                    (KeyAction::Open, "open"),
                ]
                .into_iter()
                .map(|(a, w)| (key_of(state, a), w)),
            );
            if projects {
                keys.extend(fixed(&[("Enter", "issues")]));
            }
            keys
        }
        Section::GitHub => {
            let mut keys = fixed(&[("t", "tab"), ("j/k", "move")]);
            keys.extend(
                [
                    (KeyAction::Reload, "sync"),
                    (KeyAction::Search, "search"),
                    (KeyAction::Sort, "sort"),
                    (KeyAction::Filters, "state"),
                    (KeyAction::Open, "open"),
                ]
                .into_iter()
                .map(|(a, w)| (key_of(state, a), w)),
            );
            keys
        }
        Section::Dashboard => [
            (KeyAction::Collect, "collect now"),
            (KeyAction::Search, "search"),
            (KeyAction::AddLink, "add link"),
        ]
        .into_iter()
        .map(|(a, w)| (key_of(state, a), w))
        .collect(),
        Section::Feed(_) => [
            (KeyAction::Search, "search"),
            (KeyAction::Filters, "filters"),
            (KeyAction::Like, "like"),
            (KeyAction::Save, "save"),
            (KeyAction::Dismiss, "dismiss"),
            (KeyAction::Open, "open"),
            (KeyAction::Density, "density"),
        ]
        .into_iter()
        // A newer action can be left without a key (see `yields_default`).
        .filter(|(a, _)| !a.yields_default() || state.keymap.values().any(|b| b == a))
        .map(|(a, w)| (key_of(state, a), w))
        .collect(),
    };
    hints.push((key_of(state, KeyAction::Palette), "commands"));
    hints.push((key_of(state, KeyAction::Help), "help"));
    hints.push((key_of(state, KeyAction::Quit), "quit"));
    hints
}

fn draw_status(frame: &mut Frame, area: Rect, state: &State, theme: &Theme) {
    if let crate::state::Mode::Search { input, .. } = &state.mode {
        draw_search_bar(frame, area, state, input, theme);
        return;
    }
    let line = if let Some((text, level)) = &state.message {
        let style = match level {
            Level::Info => theme.dim(),
            Level::Success => theme.good(),
            Level::Error => theme.bad(),
        };
        Line::from(Span::styled(format!(" {text}"), style))
    } else {
        let mut spans = vec![Span::raw(" ")];
        for (key, what) in hints(state) {
            spans.push(Span::styled(format!(" {key} "), theme.key()));
            spans.push(Span::styled(format!(" {what}  "), theme.muted()));
        }
        Line::from(spans)
    };
    frame.render_widget(
        Paragraph::new(line).style(Style::new().bg(theme.p.bg0_h)),
        area,
    );
    if let Some(progress) = state.collecting.as_ref().filter(|_| area.width >= MEDIUM) {
        let mut spans = vec![Span::styled(
            format!(
                "⟳ {}/{} ",
                progress.done.min(progress.total),
                progress.total
            ),
            theme.warn(),
        )];
        spans.extend(widgets::progress_bar(theme, progress.ratio(), 16));
        spans.push(Span::styled(
            format!(" +{} new ", progress.new),
            theme.good(),
        ));
        frame.render_widget(Paragraph::new(Line::from(spans).right_aligned()), area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use sentri_app::Ranked;
    use sentri_core::{
        CanonicalUrl, Category, FeedItem, InteractionState, Opportunity, OpportunityId, Reason,
        Relevance, SourceKind,
    };

    use crate::state::{Density, Mode, Msg};

    fn sample() -> Ranked {
        let url = CanonicalUrl::parse("https://devpost.com/hack").unwrap();
        let mut o = Opportunity::new(
            SourceKind::Devpost,
            "manual",
            url.as_str(),
            &url,
            "AI Hackathon Cusco",
            Utc::now(),
        );
        o.category = Category::Hackathon;
        o.location = Some("Cusco".into());
        o.dates.deadline = Some(Utc::now() + Duration::days(5));
        o.perks.travel_covered = Some(true);
        Ranked {
            stars_week: None,
            item: FeedItem {
                id: OpportunityId(1),
                opportunity: o,
                state: InteractionState {
                    saved: true,
                    ..InteractionState::default()
                },
            },
            relevance: Relevance {
                score: 42,
                reasons: vec![Reason {
                    points: 42,
                    text: "Matches interest 'AI'".into(),
                }],
                ..Relevance::default()
            },
        }
    }

    fn render(width: u16, height: u16, state: &mut State) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|f| draw(f, state, &Theme::default()))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer
            .content()
            .chunks(usize::from(width))
            .map(|row| {
                row.iter()
                    .map(ratatui::buffer::Cell::symbol)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn wide_layout_shows_sidebar_feed_and_details() {
        let mut state = State::default();
        state.on_msg(Msg::loaded(vec![sample()]));
        let screen = render(140, 40, &mut state);
        assert!(screen.contains("SENTRI"));
        assert!(screen.contains("Dashboard"));
        assert!(screen.contains("AI Hackathon Cusco"));
        assert!(screen.contains(" DP "), "source badge");
        assert!(screen.contains("in 5d"));
        assert!(screen.contains("SENTRI recommendation"));
        assert!(screen.contains("Matches interest 'AI'"));
        assert!(screen.contains('★'));
    }

    #[test]
    fn github_section_draws_from_stored_data_only() {
        use sentri_core::github::{Analysis, Project, Repo};
        let mut state = State {
            section: Section::ALL
                .iter()
                .position(|s| *s == Section::GitHub)
                .unwrap(),
            ..State::default()
        };
        let screen = render(140, 40, &mut state);
        assert!(screen.contains("Loading"), "before the first read");
        let now = chrono::Utc::now();
        let repo = Repo {
            id: 1,
            name: "sentri".into(),
            full_name: "me/sentri".into(),
            html_url: "https://github.com/me/sentri".into(),
            description: Some("Opportunity radar".into()),
            language: Some("Rust".into()),
            pushed_at: Some(now - chrono::Duration::days(2)),
            stars: 7,
            ..Repo::default()
        };
        let project = Project {
            repo,
            analysis: Some(Analysis {
                languages: vec![("Rust".into(), 100)],
                weekly_commits: Some(vec![0, 2, 5]),
                ..Analysis::default()
            }),
            ..Project::default()
        };
        let stack = sentri_core::github::StackProfile::build(std::slice::from_ref(&project), now);
        let profile = sentri_core::github::TechProfile::build(
            std::slice::from_ref(&project),
            &sentri_core::github::Exclusions::default(),
            now,
        );
        state.on_msg(Msg::GitHub(Box::new(sentri_app::ProjectsView {
            account: Some("me".into()),
            projects: vec![project],
            stack,
            profile,
            now,
            ..sentri_app::ProjectsView::default()
        })));
        let screen = render(140, 40, &mut state);
        assert!(screen.contains("1 repos · 1 active"), "{screen}");
        assert!(screen.contains("never synced"));
        assert!(screen.contains("sentri"));
        assert!(screen.contains("pushed in the last"), "criteria shown");
        assert!(screen.contains("https://github.com/me/sentri"));
        state.github.tab = crate::state::github::Tab::Stack;
        let screen = render(140, 40, &mut state);
        assert!(screen.contains("100.0%"), "{screen}");
        assert!(screen.contains("predominant"), "{screen}");
        assert!(screen.contains("never experience"));
        assert!(screen.contains("Language of sentri"));
        for (w, h) in [(40, 10), (20, 5), (80, 24)] {
            render(w, h, &mut state);
        }
    }

    #[test]
    fn explore_shows_the_lists_and_why_each_project_fits() {
        use sentri_core::github::contrib::{Factor, Match};
        use sentri_core::github::explore::{Pick, Similar};
        use sentri_core::github::{OssRepo, Repo};
        let mut state = State {
            section: Section::ALL
                .iter()
                .position(|s| *s == Section::GitHub)
                .unwrap(),
            ..State::default()
        };
        state.on_msg(Msg::OpenSource(Box::new(sentri_app::OpenSourceView {
            account: Some("me".into()),
            picks: vec![Pick {
                repo: OssRepo {
                    repo: Repo {
                        full_name: "a/monitor".into(),
                        ..Repo::default()
                    },
                    ..OssRepo::default()
                },
                week: Some(300),
                similar: Some(Similar {
                    project: "radar".into(),
                    shared: vec!["tui".into()],
                    weight: 10,
                }),
                score: Match {
                    points: 25,
                    factors: vec![Factor {
                        points: 25,
                        text: "written in Rust".into(),
                    }],
                    tech_match: true,
                    ..Match::default()
                },
                ..Pick::default()
            }],
            now: chrono::Utc::now(),
            ..sentri_app::OpenSourceView::default()
        })));
        state.github.tab = crate::state::github::Tab::Explore;
        let screen = render(160, 45, &mut state);
        assert!(screen.contains("a/monitor"), "{screen}");
        assert!(screen.contains("+300 this week"), "{screen}");
        assert!(screen.contains("In common with your radar"), "{screen}");
        assert!(screen.contains("+25 written in Rust"), "{screen}");
        state.github.explore.list = sentri_core::github::explore::List::Month;
        let screen = render(160, 45, &mut state);
        assert!(screen.contains("Nothing read yet"), "{screen}");
        for (w, h) in [(40, 10), (20, 5), (80, 24)] {
            render(w, h, &mut state);
        }
    }

    #[test]
    fn open_source_and_contributions_draw_from_stored_data_only() {
        use sentri_core::github::contrib::{Factor, Match};
        use sentri_core::github::{
            Contribution, Issue, OssRepo, Release, Repo, RepoActivity, Track, Tracking,
        };
        let mut state = State {
            section: Section::ALL
                .iter()
                .position(|s| *s == Section::GitHub)
                .unwrap(),
            ..State::default()
        };
        state.github.tab = crate::state::github::Tab::OpenSource;
        assert!(render(140, 40, &mut state).contains("Loading"));
        let now = chrono::Utc::now();
        let repo = Repo {
            id: 10,
            name: "axum".into(),
            full_name: "tokio-rs/axum".into(),
            html_url: "https://github.com/tokio-rs/axum".into(),
            description: Some("Web framework".into()),
            language: Some("Rust".into()),
            pushed_at: Some(now - chrono::Duration::days(20)),
            stars: 20_000,
            ..Repo::default()
        };
        let oss = OssRepo {
            repo: repo.clone(),
            starred: true,
            activity: Some(RepoActivity {
                checked_at: Some(now),
                pushed_at: repo.pushed_at,
                releases: vec![Release {
                    tag: "v0.9.0".into(),
                    name: None,
                    published_at: Some(now - chrono::Duration::days(3)),
                    prerelease: false,
                    url: None,
                    summary: Some("New router".into()),
                }],
                ..RepoActivity::default()
            }),
            tracking: Tracking {
                track: Some(Track::Following),
                note: Some("read the changelog".into()),
                ..Tracking::default()
            },
            ..OssRepo::default()
        };
        let issue = sentri_app::Scored {
            contribution: Contribution {
                issue: Issue {
                    id: 100,
                    number: 7,
                    repo: "tokio-rs/axum".into(),
                    title: "Document the router".into(),
                    url: "https://github.com/tokio-rs/axum/issues/7".into(),
                    labels: vec!["good first issue".into()],
                    open: true,
                    created_at: Some(now - chrono::Duration::days(2)),
                    ..Issue::default()
                },
                ..Contribution::default()
            },
            score: Match {
                points: 40,
                factors: vec![Factor {
                    points: 25,
                    text: "Written in Rust, your main language".into(),
                }],
                ..Match::default()
            },
        };
        state.on_msg(Msg::OpenSource(Box::new(sentri_app::OpenSourceView {
            account: Some("me".into()),
            repos: vec![oss],
            contributions: vec![issue],
            now,
            ..sentri_app::OpenSourceView::default()
        })));
        let screen = render(160, 45, &mut state);
        assert!(
            screen.contains("1 starred · 1 following · 1 new releases"),
            "{screen}"
        );
        assert!(screen.contains("tokio-rs/axum"));
        assert!(screen.contains("v0.9.0"), "{screen}");
        assert!(screen.contains("New router"));
        assert!(screen.contains("read the changelog"));
        assert!(screen.contains("never synced"));
        state.github.tab = crate::state::github::Tab::Contributions;
        let screen = render(160, 45, &mut state);
        assert!(screen.contains("Document the router"), "{screen}");
        assert!(screen.contains("40 points"));
        assert!(screen.contains("your main language"));
        assert!(screen.contains("not a difficulty"));
        for (w, h) in [(40, 10), (20, 5), (80, 24)] {
            render(w, h, &mut state);
        }
    }

    #[test]
    fn search_bar_and_filter_panel_leave_results_visible() {
        let mut state = State::default();
        state.on_msg(Msg::Loaded {
            items: vec![sample()],
            total: 1234,
        });
        state.query.text = Some("cusco".into());
        state.mode = Mode::Search {
            input: crate::input::LineInput::with_value("cusco"),
            before: None,
        };
        let screen = render(140, 40, &mut state);
        assert!(screen.contains(" / cusco"));
        assert!(screen.contains("1234 results everywhere"));
        assert!(screen.contains("1/1 of 1234"));
        assert!(
            screen.contains("AI Hackathon Cusco"),
            "results stay in view"
        );

        state.query.kinds = vec![sentri_core::Kind::Hackathons, sentri_core::Kind::Events];
        state.query.statuses = vec![sentri_core::ItemStatus::Saved];
        state.query.with_travel = true;
        state.mode = Mode::Filters(crate::state::filters::FilterPanel::default());
        let screen = render(140, 40, &mut state);
        assert!(screen.contains("Filters"));
        assert!(screen.contains("Kind (2)"));
        assert!(screen.contains("(•) Relevance"));
        assert!(screen.contains("[+2 · f]"), "chips summed up: {screen}");

        state.mode = Mode::Normal;
        state.query = sentri_core::FeedQuery {
            technologies: vec!["Rust".into()],
            worldwide: true,
            ..sentri_core::FeedQuery::default()
        };
        let screen = render(140, 40, &mut state);
        assert!(
            screen.contains("[Rust]") && screen.contains("[global]"),
            "{screen}"
        );
        // Small terminals draw without panicking.
        for (w, h) in [(40, 10), (20, 5), (80, 24)] {
            render(w, h, &mut state);
        }
    }

    #[test]
    fn narrow_layout_hides_sidebar_and_details() {
        let mut state = State::default();
        state.on_msg(Msg::loaded(vec![sample()]));
        let screen = render(60, 20, &mut state);
        assert!(!screen.contains("Dashboard"));
        assert!(screen.contains("AI Hackathon"));
        assert!(!screen.contains("SENTRI recommendation"));
    }

    #[test]
    fn top_picks_mix_sources() {
        let with = |source, id| {
            let mut r = sample();
            r.item.opportunity.source = source;
            r.item.id = OpportunityId(id);
            r
        };
        let items: Vec<Ranked> = (1..=6)
            .map(|id| with(SourceKind::GetOnBoard, id))
            .chain([with(SourceKind::DevEvents, 7), with(SourceKind::Rss, 8)])
            .collect();
        let ids =
            |picked: Vec<&Ranked>| -> Vec<i64> { picked.iter().map(|r| r.item.id.0).collect() };
        assert_eq!(ids(dashboard::diversified(&items, 5, 3)), [1, 2, 3, 7, 8]);
        // Not enough variety: the rest is filled in ranking order.
        assert_eq!(
            ids(dashboard::diversified(&items, 7, 3)),
            [1, 2, 3, 7, 8, 4, 5]
        );
    }

    #[test]
    fn first_run_shows_welcome_and_progress() {
        let mut state = State {
            collecting: Some(crate::state::collect::CollectProgress {
                done: 5,
                total: 20,
                new: 34,
                first_run: true,
                ..Default::default()
            }),
            ..State::default()
        };
        let screen = render(140, 30, &mut state);
        assert!(screen.contains("Welcome to SENTRI"));
        assert!(screen.contains("from 20 sources."), "{screen}");
        assert!(screen.contains("collecting 5/20 · +34"), "header");
        assert!(screen.contains("+34 new"), "status bar");
        assert!(!screen.contains("No opportunities here yet"));
    }

    #[test]
    fn status_hints_follow_custom_shortcuts() {
        let mut keys = std::collections::BTreeMap::new();
        keys.insert("like".to_owned(), "f5".to_owned());
        let mut state = State {
            keymap: crate::state::keymap(&keys),
            ..State::default()
        };
        let screen = render(140, 20, &mut state);
        assert!(screen.contains(" f5  like"), "{screen}");
    }

    #[test]
    fn sidebar_shows_counts_that_fit() {
        let mut state = State::default();
        state.overview.counts = vec![
            (sentri_core::FeedView::Jobs, 49),
            (sentri_core::FeedView::Hackathons, 7),
            (sentri_core::FeedView::CallForSpeakers, 3),
        ];
        let screen = render(140, 30, &mut state);
        let rows: Vec<&str> = screen.lines().collect();
        let row = |label: &str| rows.iter().find(|r| r.contains(label)).copied().unwrap();
        assert!(
            row("Jobs").contains("Jobs          49 │"),
            "{}",
            row("Jobs")
        );
        assert!(row("Hackathons").contains(" 7 │"), "{}", row("Hackathons"));
        assert!(
            row("Call for").contains("Call for Spea… 3 │"),
            "{}",
            row("Call for")
        );
    }

    #[test]
    fn quitting_with_unsaved_settings_asks_first() {
        use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        let config = sentri_app::Config::parse(
            sentri_app::config::DEFAULT_CONFIG,
            std::path::Path::new("d"),
        )
        .unwrap();
        let mut state = State {
            settings: crate::state::settings::SettingsState::from_config(&config),
            ..State::default()
        };
        let row = state
            .settings
            .rows
            .iter_mut()
            .find(|r| r.key == "github.username")
            .unwrap();
        row.value = "hustavojhon".into();
        assert!(state.settings.is_dirty());

        let screen = render(140, 32, &mut state);
        assert!(
            screen.contains("Settings       ● │"),
            "sidebar marker\n{screen}"
        );
        state.on_key(key('q'));
        assert!(!state.quit, "asks first");
        assert!(render(140, 30, &mut state).contains("Unsaved settings"));
        state.on_key(key('x'));
        assert!(!state.quit, "any other key keeps working");
        state.on_key(key('q'));
        state.on_key(key('y'));
        assert!(state.quit);
    }

    #[test]
    fn empty_feed_explains_what_to_do() {
        let mut state = State::default();
        let screen = render(100, 20, &mut state);
        assert!(screen.contains("Press n to add a link"));
    }

    #[test]
    fn densities_change_card_height_and_mark_new_items() {
        let mut state = State::default();
        state.on_msg(Msg::loaded(vec![sample()]));
        for density in [Density::Compact, Density::Comfortable, Density::Detailed] {
            state.density = density;
            let screen = render(140, 30, &mut state);
            assert!(screen.contains("NEW"), "{density:?}");
            assert!(screen.contains(density.label()));
            assert_eq!(state.hit.item_height, feed::item_height(density));
        }
    }

    #[test]
    fn dashboard_and_popups_render() {
        let mut state = State {
            section: 0,
            ..State::default()
        };
        state.on_msg(Msg::loaded(vec![sample()]));
        let screen = render(120, 30, &mut state);
        assert!(screen.contains("Top recommendations"));
        assert!(screen.contains("Upcoming dates"));
        assert!(screen.contains("Discovered · 14 days"));
        let wide = render(160, 40, &mut state);
        assert!(wide.contains("Latest tech news"));
        assert!(wide.contains("Categories · sources · modality"));

        state.mode = Mode::Help;
        let help = render(120, 50, &mut state);
        assert!(help.contains("command palette"));
        assert!(help.contains("Like"), "remappable actions listed");
        state.mode = Mode::Palette {
            input: crate::input::LineInput::with_value("saved"),
            selected: 0,
        };
        assert!(render(120, 40, &mut state).contains("Go to Saved"));
    }

    #[test]
    fn calendar_month_view_renders_entries() {
        use crate::state::calendar::CalItem;
        let mut state = State {
            section: Section::ALL
                .iter()
                .position(|s| *s == Section::Calendar)
                .unwrap(),
            ..State::default()
        };
        let today = state.calendar.today;
        state.calendar.items = vec![CalItem {
            at: Utc::now(),
            date: today,
            time: Some("18:00".into()),
            title: "Rust meetup".into(),
            kind: sentri_core::EntryKind::Personal,
            category: None,
            entry_id: Some(1),
            entry: None,
            opportunity_id: None,
        }];
        let status = |connection| {
            Some(Box::new(sentri_app::GoogleStatus {
                client: Err("missing".into()),
                keyring: sentri_app::secrets::StoreStatus::Available,
                connection,
                calendar_id: "primary".into(),
                sync: sentri_app::CalendarSync::default(),
                pending: 2,
                next_auto: None,
            }))
        };
        state.calendar.google = status(sentri_app::Connection::NotConnected);
        let screen = render(160, 44, &mut state);
        assert!(screen.contains("Month view"));
        assert!(screen.contains("Mon"));
        assert!(screen.contains("Rust meetup"));
        assert!(screen.contains("Google Calendar: not connected"));
        state.calendar.google = status(sentri_app::Connection::Connected);
        let screen = render(160, 44, &mut state);
        assert!(screen.contains("synced never"), "offline-safe footer");
        assert!(screen.contains("2 pending"));
        state.calendar.sunday_first = true;
        let sunday = render(160, 44, &mut state);
        let header = sunday
            .lines()
            .find(|l| l.contains("Mon") && l.contains("Sun"))
            .unwrap();
        assert!(
            header.find("Sun") < header.find("Mon"),
            "weeks start on Sunday"
        );
        state.calendar.view = crate::state::calendar::CalView::Agenda;
        assert!(render(160, 44, &mut state).contains("Agenda from"));

        // A published entry: its detail and the delete question.
        let published = sentri_core::CalendarEntry {
            id: 9,
            opportunity_id: None,
            kind: sentri_core::EntryKind::Personal,
            title: "Team retro".into(),
            starts_at: Utc::now(),
            ends_at: None,
            all_day: false,
            notes: Some("Bring notes".into()),
            location: Some("Room 2".into()),
            time_zone: Some("Europe/Madrid".into()),
            origin: sentri_core::calendar::Origin::Local,
            google: Some(sentri_core::calendar::GoogleLink {
                calendar_id: "primary".into(),
                event_id: "sentri9".into(),
                html_link: Some("https://calendar.google.com/e9".into()),
                editable: true,
                ..sentri_core::calendar::GoogleLink::default()
            }),
            sync_state: sentri_core::calendar::SyncState::Modified,
            date_source: None,
        };
        state.calendar.dialog = Some(crate::state::calendar::Dialog::Detail(Box::new(
            published.clone(),
        )));
        let screen = render(160, 44, &mut state);
        assert!(screen.contains("SENTRI, published to Google"));
        assert!(screen.contains("changed here, not sent to Google"));
        assert!(screen.contains("Room 2"));
        state.calendar.dialog = Some(crate::state::calendar::Dialog::Delete(Box::new(published)));
        let screen = render(160, 44, &mut state);
        assert!(screen.contains("it stays in Google Calendar"));
        assert!(screen.contains("DELETE FROM GOOGLE CALENDAR"));
    }

    #[test]
    fn event_form_draws_over_any_section() {
        let mut state = State::default();
        state.calendar.zone = Some("America/Lima".into());
        let draft = sentri_core::calendar::EventDraft {
            kind: sentri_core::EntryKind::Deadline,
            title: "Grant deadline".into(),
            description: None,
            location: None,
            starts_at: None,
            ends_at: None,
            all_day: true,
            date_source: None,
        };
        state
            .calendar
            .open_draft(sentri_core::OpportunityId(1), &draft);
        let screen = render(140, 44, &mut state);
        assert!(screen.contains("Add to calendar"));
        assert!(screen.contains("Grant deadline"));
        assert!(screen.contains("No date published"));
        assert!(screen.contains("(America/Lima)"), "zone hint");
        assert!(screen.contains("does not register"));
    }

    #[test]
    fn ascii_mode_renders_only_ascii_for_ascii_content() {
        let mut item = sample();
        item.item.opportunity.location = Some("Cusco".into());
        for section in 0..Section::ALL.len() {
            let mut state = State {
                section,
                ..State::default()
            };
            state.ui.ascii_icons = true;
            state.on_msg(Msg::loaded(vec![item.clone()]));
            let screen = render(150, 44, &mut state);
            let bad: String = screen.chars().filter(|c| !c.is_ascii()).collect();
            assert!(
                bad.is_empty(),
                "section {section}: non-ASCII glyphs {bad:?}"
            );
        }
    }

    /// Long, double-width and emoji-laden content in every density, at the
    /// sizes SENTRI supports, never pushes a border out of place.
    #[test]
    fn layouts_keep_their_borders_at_every_size() {
        let mut long = sample();
        let o = &mut long.item.opportunity;
        o.title =
            "超長いタイトル 🛠\u{FE0F} with a very long English tail that never ends ".repeat(4);
        o.summary = Some("Résumé — línea con ñ, 日本語 and emoji 🚀 ".repeat(30));
        o.author.name = Some("Organización Muy Larga de la Comunidad".into());
        o.location = Some("Universidad Nacional de San Antonio Abad del Cusco".into());
        o.image_url = Some("https://img.example/a.png".into());
        let thumb = sentri_app::Thumbnail::from_pixels(4, 2, &[[200, 120, 40]; 8]).unwrap();
        for ascii in [false, true] {
            for (w, h) in [(60, 20), (80, 24), (100, 35), (170, 45)] {
                for density in [Density::Compact, Density::Comfortable, Density::Detailed] {
                    for section in 1..=11 {
                        let mut state = State {
                            section,
                            density,
                            ..State::default()
                        };
                        state.ui.ascii_icons = ascii;
                        state.on_msg(Msg::loaded(vec![long.clone(), sample()]));
                        state.on_msg(Msg::Image(
                            "https://img.example/a.png".into(),
                            Some(thumb.clone()),
                        ));
                        let screen = render(w, h, &mut state);
                        let rows: Vec<&str> = screen.lines().collect();
                        assert_eq!(rows.len(), usize::from(h));
                        let edge = if ascii { ['|', '+'] } else { ['│', '╯'] };
                        // Every body row ends with a panel border.
                        for row in &rows[1..rows.len() - 1] {
                            let last = row.chars().last().unwrap();
                            assert!(
                                edge.contains(&last) || last == '╮',
                                "{w}×{h} {density:?} section {section} ascii={ascii}:\n{screen}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn image_viewer_says_how_it_draws() {
        let thumb = sentri_app::Thumbnail::from_pixels(4, 2, &[[200, 120, 40]; 8]).unwrap();
        for (w, h) in [(60, 20), (170, 45)] {
            let mut state = State::default();
            state.on_msg(Msg::loaded(vec![sample()]));
            let url = "https://img.example/a.png".to_owned();
            state.on_msg(Msg::Image(url.clone(), Some(thumb.clone())));
            state.mode = crate::state::Mode::ImageViewer {
                url,
                title: "Poster".into(),
            };
            let screen = render(w, h, &mut state);
            assert!(screen.contains("Poster"), "{screen}");
            assert!(screen.contains("Esc"), "{screen}");
            assert!(screen.contains("4×2 px"), "{screen}");
            if w > 100 {
                assert!(screen.contains("no graphics protocol"), "{screen}");
            }
            assert!(screen.contains('▀'), "image drawn: {screen}");
        }
    }

    /// Every dashboard arrangement fits every supported size: each widget
    /// alone, all of them, compact and detailed, Unicode and ASCII.
    #[test]
    fn dashboard_layouts_fit_every_size() {
        use crate::state::presentation::{DashboardPrefs, Widget};
        let mut job = sample();
        job.item.opportunity.category = sentri_core::Category::Job;
        job.item.opportunity.perks.benefits = Some("USD 2000 / month".into());
        let all = DashboardPrefs::default();
        let titles = [
            (Widget::Activity, "Discovered"),
            (Widget::Interactions, "Likes"),
            (Widget::Distribution, "Categories"),
            (Widget::Recommendations, "Top recommendations"),
            (Widget::Upcoming, "Upcoming dates"),
            (Widget::News, "Latest tech news"),
            (Widget::Jobs, "1 open"),
            (Widget::Metrics, "found"),
        ];
        for ascii in [false, true] {
            for (w, h) in [(60, 20), (80, 24), (100, 35), (170, 45)] {
                for compact in [false, true] {
                    let mut variants = vec![all.widgets.clone(), Vec::new()];
                    variants.extend(titles.iter().map(|(widget, _)| vec![*widget]));
                    for widgets in variants {
                        let mut state = State {
                            section: 0,
                            dashboard: DashboardPrefs {
                                compact,
                                widgets: widgets.clone(),
                                ..all.clone()
                            },
                            ..State::default()
                        };
                        state.ui.ascii_icons = ascii;
                        state.on_msg(Msg::loaded(vec![sample(), job.clone()]));
                        let screen = render(w, h, &mut state);
                        assert_eq!(screen.lines().count(), usize::from(h));
                        if let [widget] = widgets.as_slice()
                            && !(ascii && *widget == Widget::Interactions)
                        {
                            let title = titles.iter().find(|(x, _)| x == widget).unwrap().1;
                            assert!(
                                screen.contains(title),
                                "{w}×{h} compact={compact} {widget:?}:\n{screen}"
                            );
                        }
                        if widgets.is_empty() {
                            assert!(screen.contains("widget is hidden"), "{screen}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn settings_say_how_images_are_drawn() {
        let mut state = State {
            section: Section::ALL.len() - 1,
            ..State::default()
        };
        let screen = render(120, 30, &mut state);
        assert!(screen.contains("Images   half blocks"), "{screen}");
        assert!(screen.contains("sentri terminal"), "{screen}");
    }

    #[test]
    fn narrow_terminals_keep_a_section_rail() {
        let mut state = State::default();
        state.on_msg(Msg::loaded(vec![sample()]));
        let screen = render(64, 24, &mut state);
        assert_eq!(state.hit.sidebar.width, RAIL_WIDTH);
        let rows: Vec<&str> = screen.lines().collect();
        assert!(rows.iter().any(|r| r.starts_with("│ 1◆")), "{screen}");
        assert!(
            rows.iter().any(|r| r.starts_with("│ 7⚡")),
            "wide icons fit: {screen}"
        );
        let screen = render(58, 24, &mut state);
        assert_eq!(
            state.hit.sidebar.width, 0,
            "too narrow: Tab switches sections\n{screen}"
        );
        state.ui.show_sidebar = false;
        render(70, 24, &mut state);
        assert_eq!(state.hit.sidebar.width, 0, "hidden sidebar stays hidden");
    }

    #[test]
    fn records_hit_areas_for_mouse() {
        let mut state = State::default();
        state.on_msg(Msg::loaded(vec![sample()]));
        render(140, 40, &mut state);
        assert_eq!(state.hit.sidebar.width, SIDEBAR_WIDTH);
        assert!(state.hit.list.width > 0);
        assert_eq!(state.hit.item_height, feed::item_height(state.density));
    }
}
