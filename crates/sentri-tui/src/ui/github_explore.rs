//! GitHub › Explore: the four lists, the projects and why each is there.
//! Drawn from the stored view only.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List as ListWidget, ListItem, ListState, Paragraph, Wrap};
use sentri_app::OpenSourceView;
use sentri_core::github::Pick;
use sentri_core::github::explore::{self, List};

use super::github_oss::{date, empty, field, no_username, sync_spans};
use super::widgets::panel;
use crate::state::State;
use crate::state::github_explore::ExploreTab;
use crate::theme::Theme;

pub fn render(frame: &mut Frame, overview: Rect, body: Rect, state: &State, theme: &Theme) {
    let tab = &state.github.explore;
    let Some(view) = state.github.oss.view.as_deref() else {
        frame.render_widget(
            Paragraph::new(Span::styled("Loading…", theme.muted())),
            body,
        );
        return;
    };
    let mut spans = Vec::new();
    for list in List::ALL {
        let style = if list == tab.list {
            theme.badge(theme.p.aqua)
        } else {
            theme.muted()
        };
        spans.push(Span::styled(format!(" {} ", list.label()), style));
    }
    spans.push(Span::styled("  f switches", theme.dim()));
    spans.extend(sync_spans(
        &view.explore_sync,
        state.github.explore.syncing,
        view.now,
        theme,
    ));
    frame.render_widget(Paragraph::new(Line::from(spans)), overview);
    let body = body.inner(ratatui::layout::Margin::new(0, 1));
    if view.account.is_none() {
        no_username(frame, body, theme);
        return;
    }
    let feed = state.ui.feed_width.clamp(30, 80);
    let [list_area, detail_area] = Layout::horizontal([
        Constraint::Percentage(feed),
        Constraint::Percentage(100 - feed),
    ])
    .areas(body);
    pick_list(frame, list_area, tab, view, theme);
    let block = panel(theme, "Why", false);
    let inner = block.inner(detail_area);
    frame.render_widget(block, detail_area);
    if let Some(p) = tab.selected(Some(view)) {
        frame.render_widget(
            Paragraph::new(detail(p, view, theme))
                .wrap(Wrap { trim: false })
                .scroll((tab.detail_scroll, 0)),
            inner,
        );
    }
}

fn pick_list(
    frame: &mut Frame,
    area: Rect,
    tab: &ExploreTab,
    view: &OpenSourceView,
    theme: &Theme,
) {
    let picks = tab.picks(Some(view));
    let mut title = format!(
        "{} {} · {}",
        tab.list.label(),
        picks.len(),
        tab.list.order()
    );
    if let Some(input) = &tab.input {
        title = format!("{} · /{}▏", tab.list.label(), input.value());
    } else if !tab.text.is_empty() {
        title = format!("{} {} · /{}", tab.list.label(), picks.len(), tab.text);
    }
    let block = panel(theme, &title, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if picks.is_empty() {
        let text = if view.explore_sync.synced_at.is_none() {
            "Nothing read yet. Press r to look for projects: trending this week and month, \
             and similar to your repositories (read-only)."
        } else if !tab.text.is_empty() {
            "No project matches. Esc clears the search."
        } else if view.profile.is_empty() {
            "SENTRI does not know your repositories yet: sync them in Repos (t, then r), \
             then press r here."
        } else {
            "Nothing in this list for now. f shows another one."
        };
        empty(frame, inner, text, theme);
        return;
    }
    let width = usize::from(inner.width);
    let items: Vec<ListItem> = picks
        .iter()
        .map(|p| item(p, tab.list, width, theme))
        .collect();
    let mut list_state = ListState::default().with_selected(Some(tab.selected));
    frame.render_stateful_widget(
        ListWidget::new(items)
            .highlight_style(theme.selected())
            .highlight_symbol("▌"),
        inner,
        &mut list_state,
    );
}

fn item(p: &Pick, list: List, width: usize, theme: &Theme) -> ListItem<'static> {
    let repo = &p.repo.repo;
    let lead = match list {
        List::ForYou => format!("{:>3} ", p.score.points),
        List::Week => format!("{:>7} ", format!("+{}", p.week.unwrap_or(0))),
        List::Month => format!("{:>7} ", format!("+{}", p.month.unwrap_or(0))),
        List::Similar => String::new(),
    };
    let indent = " ".repeat(lead.len());
    let mut first = vec![
        Span::styled(lead, theme.accent()),
        Span::styled(
            repo.full_name.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ];
    if p.repo.following() {
        first.push(Span::styled(" following", theme.good()));
    } else if p.repo.starred {
        first.push(Span::styled(" starred", theme.good()));
    }
    let mut facts = vec![format!("★ {}", repo.stars)];
    facts.extend(repo.language.clone());
    first.push(Span::styled(
        format!("  {}", facts.join(" · ")),
        theme.dim(),
    ));
    let about = match (&p.similar, list) {
        (Some(s), List::Similar) => {
            format!("like your {}: {}", s.project, s.shared.join(", "))
        }
        _ => repo.description.clone().unwrap_or_default(),
    };
    let about: String = format!("{indent}{about}")
        .chars()
        .take(width.saturating_sub(2))
        .collect();
    ListItem::new(vec![Line::from(first), Line::styled(about, theme.muted())])
}

fn detail(p: &Pick, view: &OpenSourceView, theme: &Theme) -> Vec<Line<'static>> {
    let repo = &p.repo.repo;
    let mut lines = vec![
        Line::styled(
            repo.full_name.clone(),
            theme.title().add_modifier(Modifier::BOLD),
        ),
        Line::raw(repo.description.clone().unwrap_or_default()),
        Line::raw(""),
        field(
            "stars",
            format!("★ {} · {} forks", repo.stars, repo.forks),
            theme,
        ),
    ];
    let gains = explore::gains(p);
    if !gains.is_empty() {
        lines.push(field("gained", gains, theme));
    }
    if let Some(language) = &repo.language {
        lines.push(field("language", language.clone(), theme));
    }
    if !repo.topics.is_empty() {
        lines.push(field("topics", repo.topics.join(", "), theme));
    }
    if let Some(license) = &repo.license {
        lines.push(field("license", license.clone(), theme));
    }
    // GitHub Trending does not say when the code last changed.
    if repo.pushed_at.is_some() {
        lines.push(field("pushed", date(repo.pushed_at, view.now), theme));
    }
    if let Some(s) = &p.similar {
        lines.push(Line::raw(""));
        lines.push(Line::styled(
            format!("In common with your {}", s.project),
            theme.muted(),
        ));
        lines.push(Line::raw(s.shared.join(", ")));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!("Why it fits · {} points", p.score.points),
        theme.muted(),
    ));
    if p.score.factors.is_empty() {
        lines.push(Line::raw("nothing in common with your profile"));
    }
    for f in &p.score.factors {
        lines.push(Line::from(vec![
            Span::styled(format!("{:>+4} ", f.points), theme.accent()),
            Span::raw(f.text.clone()),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(field(
        "tracking",
        if p.repo.following() {
            "following (s stops)"
        } else {
            "s follows its releases and issues · d hides it"
        },
        theme,
    ));
    lines.push(Line::styled(repo.html_url.clone(), theme.accent()));
    lines
}
