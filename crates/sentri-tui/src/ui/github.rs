//! GitHub section: tabs, a one-line overview and the tab body.
//!
//! Everything drawn here comes from the stored view; nothing is fetched
//! while rendering.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use sentri_app::ProjectsView;
use sentri_core::github::{
    Activity, Confidence, Project, Recommendation, Tier, activity, tech::TechKind,
};

use super::charts::bar;
use super::widgets::panel;
use crate::state::State;
use crate::state::github::{GitHubState, Tab};
use crate::theme::Theme;

pub fn render(frame: &mut Frame, area: Rect, state: &State, theme: &Theme) {
    let gh = &state.github;
    let block = panel(theme, "GitHub", true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let [tabs, overview, body] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);
    frame.render_widget(Paragraph::new(tab_line(gh.tab, theme)), tabs);
    if gh.tab == Tab::Explore {
        super::github_explore::render(frame, overview, body, state, theme);
        return;
    }
    if !gh.tab.my_projects() {
        let projects = gh.tab == Tab::OpenSource;
        super::github_oss::render(frame, overview, body, state, projects, theme);
        return;
    }
    let Some(view) = gh.view.as_deref() else {
        frame.render_widget(
            Paragraph::new(Span::styled("Loading…", theme.muted())),
            body,
        );
        return;
    };
    frame.render_widget(Paragraph::new(overview_line(gh, view, theme)), overview);
    let body = body.inner(ratatui::layout::Margin::new(0, 1));
    if view.account.is_none() {
        let text = vec![
            Line::styled("No GitHub username configured.", theme.title()),
            Line::styled(
                "Set it in Settings (or [github] username in config.toml) to list your \
                 public repositories. Nothing is requested until you do.",
                theme.muted(),
            ),
        ];
        frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), body);
        return;
    }
    match gh.tab {
        Tab::Repos => repos(frame, body, state, view, theme),
        Tab::Stack => stack(frame, body, &state.github, view, theme),
        Tab::Insights => insights(frame, body, gh, view, theme),
        Tab::Explore | Tab::OpenSource | Tab::Contributions => {}
    }
}

fn tab_line(current: Tab, theme: &Theme) -> Line<'static> {
    let mut spans = vec![Span::styled("My Projects ", theme.muted())];
    for tab in Tab::ALL {
        if tab == Tab::Explore {
            spans.push(Span::styled("│ ", theme.muted()));
        }
        let style = if tab == current {
            theme.badge(theme.p.yellow)
        } else {
            Style::new().fg(theme.p.fg)
        };
        spans.push(Span::styled(format!(" {} ", tab.label()), style));
        spans.push(Span::raw(" "));
    }
    spans.push(Span::styled("  t/T switch", theme.dim()));
    Line::from(spans)
}

/// "3h ago", "just now": how old the last sync is.
pub fn ago(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (now - t).num_minutes().max(0);
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min ago"),
        60..=2879 => format!("{}h ago", minutes / 60),
        _ => format!("{}d ago", minutes / 1440),
    }
}

fn overview_line(gh: &GitHubState, view: &ProjectsView, theme: &Theme) -> Line<'static> {
    let own: Vec<&Project> = view.projects.iter().filter(|p| !p.repo.fork).collect();
    let active = own
        .iter()
        .filter(|p| Activity::of(&p.repo, view.now) == Activity::Active)
        .count();
    let languages: Vec<&str> = view
        .stack
        .languages
        .iter()
        .take(3)
        .map(|l| l.name.as_str())
        .collect();
    let mut parts = vec![
        format!("{} repos", own.len()),
        format!("{active} active"),
        format!("{} technologies", view.stack.technologies.len()),
    ];
    if !languages.is_empty() {
        parts.push(languages.join(", "));
    }
    let mut spans = vec![Span::styled(parts.join(" · "), theme.accent())];
    let synced = view.sync.listed_at.map_or_else(
        || "never synced · r syncs".to_owned(),
        |t| format!("synced {}", ago(t, view.now)),
    );
    spans.push(Span::styled(format!("  {synced}"), theme.muted()));
    let pending = view.pending();
    if pending > 0 {
        spans.push(Span::styled(
            format!(" · {pending} pending analysis"),
            theme.warn(),
        ));
    }
    if let (Some(left), Some(limit)) = (view.sync.rate_remaining, view.sync.rate_limit) {
        spans.push(Span::styled(
            format!(" · quota {left}/{limit}"),
            theme.dim(),
        ));
    }
    if gh.syncing {
        spans.push(Span::styled("  ⟳ syncing", theme.warn()));
    } else if view.sync.consecutive_failures > 0 {
        let retry = view
            .sync
            .next_attempt_at
            .filter(|t| *t > view.now)
            .map(|t| format!(" (retry after {})", t.format("%H:%M UTC")))
            .unwrap_or_default();
        spans.push(Span::styled(
            format!("  last sync failed{retry}"),
            theme.bad(),
        ));
    }
    if view.include_private && !view.token.present() {
        spans.push(Span::styled("  token not found: public only", theme.warn()));
    }
    Line::from(spans)
}

fn activity_glyph(state: Activity, theme: &Theme) -> Span<'static> {
    match state {
        Activity::Active => Span::styled("● ", theme.good()),
        Activity::Occasional => Span::styled("◐ ", theme.warn()),
        Activity::Inactive => Span::styled("○ ", theme.muted()),
        Activity::Archived => Span::styled("▪ ", theme.muted()),
    }
}

fn markers(p: &Project, now: DateTime<Utc>, theme: &Theme) -> Vec<Span<'static>> {
    let mut out = Vec::new();
    let mut tag = |text: &str, style: Style| {
        out.push(Span::styled(format!(" {text}"), style));
    };
    if p.repo.private {
        tag("private", theme.warn());
    }
    if p.repo.fork {
        tag("fork", theme.muted());
    }
    if p.repo.archived {
        tag("archived", theme.muted());
    }
    if activity::is_new(&p.repo, now) {
        tag("new", theme.good());
    }
    if p.missing_since.is_some() {
        tag("not listed anymore", theme.bad());
    }
    out
}

fn repo_item<'a>(p: &'a Project, view: &ProjectsView, width: usize, theme: &Theme) -> ListItem<'a> {
    let now = view.now;
    let state = Activity::of(&p.repo, now);
    let mut first = vec![
        activity_glyph(state, theme),
        Span::styled(
            p.repo.name.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ];
    first.extend(markers(p, now, theme));
    if view.exclusions.excludes_repo(&p.repo.full_name) {
        first.push(Span::styled("  excluded", theme.warn()));
    }
    let mut facts = Vec::new();
    if let Some(lang) = &p.repo.language {
        facts.push(lang.clone());
    }
    facts.push(format!("★ {}", p.repo.stars));
    if let Some(days) = activity::days_since_push(&p.repo, now) {
        facts.push(if days == 0 {
            "today".into()
        } else {
            format!("{days}d")
        });
    }
    first.push(Span::styled(
        format!("  {}", facts.join(" · ")),
        theme.dim(),
    ));
    let description: String = p
        .repo
        .description
        .as_deref()
        .unwrap_or("")
        .chars()
        .take(width.saturating_sub(4))
        .collect();
    ListItem::new(vec![
        Line::from(first),
        Line::styled(format!("  {description}"), theme.muted()),
    ])
}

fn repos(frame: &mut Frame, area: Rect, state: &State, view: &ProjectsView, theme: &Theme) {
    let gh = &state.github;
    let feed = state.ui.feed_width.clamp(30, 80);
    let [list_area, detail_area] = Layout::horizontal([
        Constraint::Percentage(feed),
        Constraint::Percentage(100 - feed),
    ])
    .areas(area);
    let visible = gh.visible();
    let mut title = format!(
        "Repositories {}/{} · sort: {}",
        visible.len(),
        view.projects.len(),
        gh.sort.label()
    );
    if let Some(s) = gh.state {
        let _ = write!(title, " · {}", s.label());
    }
    if let Some(input) = &gh.input {
        let _ = write!(title, " · /{}▏ (⇥ search everywhere)", input.value());
    } else if !gh.text.is_empty() {
        let _ = write!(title, " · /{}", gh.text);
    }
    let block = panel(theme, &title, true);
    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);
    if visible.is_empty() {
        let text = if view.projects.is_empty() {
            "No repositories stored yet. Press r to sync (public repositories only, read-only)."
        } else {
            "No repository matches. Esc clears the search and state filter."
        };
        frame.render_widget(
            Paragraph::new(Span::styled(text, theme.muted())).wrap(Wrap { trim: true }),
            inner,
        );
    } else {
        let width = usize::from(inner.width);
        let items: Vec<ListItem> = visible
            .iter()
            .map(|p| repo_item(p, view, width, theme))
            .collect();
        let mut list_state = ListState::default().with_selected(Some(gh.selected));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_style(theme.selected())
                .highlight_symbol("▌"),
            inner,
            &mut list_state,
        );
    }
    let block = panel(theme, "Details", false);
    let inner = block.inner(detail_area);
    frame.render_widget(block, detail_area);
    if let Some(p) = visible.get(gh.selected) {
        let lines = repo_detail(p, view, usize::from(inner.width), theme);
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((gh.detail_scroll, 0)),
            inner,
        );
    }
}

fn field(label: &str, value: impl Into<String>, theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<10}"), theme.muted()),
        Span::raw(value.into()),
    ])
}

fn date(t: Option<DateTime<Utc>>) -> String {
    t.map_or_else(|| "unknown".into(), |t| t.format("%Y-%m-%d").to_string())
}

/// Thousandths as a percentage with one decimal ("66.6%").
fn percent(permille: u64) -> String {
    format!("{}.{}%", permille / 10, permille % 10)
}

const SPARK: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

/// One block per week; the tallest week is a full block.
pub fn sparkline(weeks: &[u32]) -> String {
    let max = weeks.iter().copied().max().unwrap_or(0);
    weeks
        .iter()
        .map(|&n| {
            if n == 0 || max == 0 {
                ' '
            } else {
                let level = u64::from(n) * 7 / u64::from(max);
                SPARK[usize::try_from(level).unwrap_or(7).min(7)]
            }
        })
        .collect()
}

fn activity_lines(p: &Project, view: &ProjectsView, theme: &Theme) -> Vec<Line<'static>> {
    let now = view.now;
    let state = Activity::of(&p.repo, now);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!("{:<10}", "Status"), theme.muted()),
            activity_glyph(state, theme),
            Span::raw(state.label()),
            Span::styled(format!(" — {}", state.criteria()), theme.dim()),
        ]),
        field(
            "Pushed",
            format!(
                "{} · updated {} · created {}",
                date(p.repo.pushed_at),
                date(p.repo.updated_at),
                date(p.repo.created_at)
            ),
            theme,
        ),
    ];
    let commits = p.analysis.as_ref().and_then(|a| {
        let weeks = a.weekly_commits.as_ref()?;
        let recent = &weeks[weeks.len().saturating_sub(26)..];
        if recent.iter().all(|&n| n == 0) {
            return Some("none in the last 26 weeks".to_owned());
        }
        Some(format!(
            "{} {} in 12 weeks (26 shown, all authors)",
            sparkline(recent),
            a.commits_in(12).unwrap_or(0)
        ))
    });
    lines.push(field(
        "Commits",
        commits.unwrap_or_else(|| {
            "not available yet (GitHub computes them; next sync retries)".into()
        }),
        theme,
    ));
    let growth = activity::growth(&p.snapshots, now.date_naive()).map_or_else(
        || {
            let since = p.snapshots.first().map(|s| s.day.to_string());
            match since {
                Some(day) => format!("not enough history yet (counting since {day})"),
                None => "no history yet".into(),
            }
        },
        |g| format!("{:+} ★ · {:+} forks in {} days", g.stars, g.forks, g.days()),
    );
    lines.push(field("Growth", growth, theme));
    lines
}

fn counts_line(p: &Project, theme: &Theme) -> Line<'static> {
    let pulls = p
        .analysis
        .as_ref()
        .and_then(|a| a.open_pulls)
        .map(|n| {
            if n >= 100 {
                " (100+ pull requests)".to_owned()
            } else {
                format!(" ({n} pull requests)")
            }
        })
        .unwrap_or_default();
    field(
        "Counts",
        format!(
            "★ {} · {} forks · {} open issues and PRs{pulls}",
            p.repo.stars, p.repo.forks, p.repo.open_issues
        ),
        theme,
    )
}

fn technology_lines(p: &Project, theme: &Theme) -> Vec<Line<'static>> {
    let Some(a) = &p.analysis else {
        return vec![Line::styled(
            "Not analyzed yet: r syncs (analysis is incremental and keeps an API quota reserve).",
            theme.warn(),
        )];
    };
    let mut lines = Vec::new();
    if !p.analysis_current() {
        lines.push(Line::styled(
            format!(
                "Analysis from {}; newer pushes are pending.",
                date(a.analyzed_at)
            ),
            theme.warn(),
        ));
    }
    if !a.languages.is_empty() {
        let total: u64 = a.languages.iter().map(|(_, b)| b).sum();
        let shown: Vec<String> = a
            .languages
            .iter()
            .take(5)
            .map(|(l, b)| format!("{l} {}", percent(b * 1000 / total.max(1))))
            .collect();
        lines.push(field("Languages", shown.join(" · "), theme));
    }
    let detections = p.detections();
    for (confidence, title) in [
        (Confidence::Detected, "Detected (direct evidence)"),
        (Confidence::Inferred, "Inferred (indirect signal)"),
    ] {
        let techs: Vec<_> = detections
            .iter()
            .filter(|d| d.confidence == confidence && d.kind != TechKind::Language)
            .collect();
        if techs.is_empty() {
            continue;
        }
        lines.push(Line::styled(title.to_owned(), theme.title()));
        for d in techs {
            let evidence = d
                .evidence
                .first()
                .map(sentri_core::github::Evidence::describe)
                .unwrap_or_default();
            lines.push(Line::from(vec![
                Span::raw(format!("  {}", d.name)),
                Span::styled(format!("  {evidence}"), theme.dim()),
            ]));
        }
    }
    if a.tree_truncated {
        lines.push(Line::styled(
            "GitHub truncated the file list: some files were not analyzed.",
            theme.dim(),
        ));
    }
    lines
}

fn repo_detail(
    p: &Project,
    view: &ProjectsView,
    width: usize,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let mut title = vec![Span::styled(
        p.repo.full_name.clone(),
        theme.title().add_modifier(Modifier::BOLD),
    )];
    title.extend(markers(p, view.now, theme));
    let mut lines = vec![Line::from(title)];
    if let Some(d) = &p.repo.description {
        lines.push(Line::raw(d.clone()));
    }
    lines.push(Line::styled(
        p.repo.html_url.clone(),
        Style::new().fg(theme.p.blue),
    ));
    if view.exclusions.excludes_repo(&p.repo.full_name) {
        lines.push(Line::styled(
            "Excluded from the analysis and recommendations (x includes it again).",
            theme.warn(),
        ));
    }
    lines.push(Line::raw(""));
    lines.extend(activity_lines(p, view, theme));
    lines.push(counts_line(p, theme));
    lines.push(field(
        "License",
        p.repo
            .license
            .clone()
            .unwrap_or_else(|| "none detected".into()),
        theme,
    ));
    if !p.repo.topics.is_empty() {
        lines.push(field("Topics", p.repo.topics.join(", "), theme));
    }
    let releases = p.analysis.as_ref().map_or_else(
        || "unknown".to_owned(),
        |a| {
            if a.releases.is_empty() {
                "none".into()
            } else {
                a.releases
                    .iter()
                    .take(3)
                    .map(|r| format!("{} ({})", r.tag, date(r.published_at)))
                    .collect::<Vec<_>>()
                    .join(" · ")
            }
        },
    );
    lines.push(field("Releases", releases, theme));
    lines.push(Line::raw(""));
    lines.extend(technology_lines(p, theme));
    let related: Vec<&Recommendation> = view
        .recommendations
        .iter()
        .filter(|r| r.repo.as_deref() == Some(p.repo.full_name.as_str()))
        .collect();
    if !related.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Recommendations", theme.title()));
        for r in related {
            lines.push(Line::raw(format!("  • {}", r.title)));
            lines.push(Line::styled(format!("    {}", r.action), theme.dim()));
        }
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "o open on GitHub · J/K scroll"
            .chars()
            .take(width.max(1))
            .collect::<String>(),
        theme.dim(),
    ));
    lines
}

fn stack(frame: &mut Frame, area: Rect, gh: &GitHubState, view: &ProjectsView, theme: &Theme) {
    let stack = &view.stack;
    let [left, right] =
        Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(area);
    let block = panel(theme, "Languages", true);
    let inner = block.inner(left);
    frame.render_widget(block, left);
    let mut lines = vec![Line::styled(
        format!(
            "Share of all code bytes in {} analyzed of {} own repositories, \
             as GitHub's languages API counts them.",
            stack.analyzed, stack.repos
        ),
        theme.dim(),
    )];
    let bar_width = inner.width.saturating_sub(22).clamp(4, 30);
    for l in stack.languages.iter().filter(|l| l.bytes > 0).take(10) {
        let drawn = bar(i64::from(l.permille), 1000, bar_width);
        let pad = usize::from(bar_width).saturating_sub(drawn.chars().count());
        let name: String = l.name.chars().take(12).collect();
        lines.push(Line::from(vec![
            Span::raw(format!("{name:<12} ")),
            Span::styled(drawn, Style::new().fg(theme.p.aqua)),
            Span::raw(" ".repeat(pad)),
            Span::styled(
                format!(" {}", percent(u64::from(l.permille))),
                theme.muted(),
            ),
        ]));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "Primary language (repositories)",
        theme.title(),
    ));
    let mut primary: Vec<_> = stack
        .languages
        .iter()
        .filter(|l| l.primary_in > 0)
        .collect();
    primary.sort_by_key(|l| std::cmp::Reverse(l.primary_in));
    for l in primary.iter().take(6) {
        lines.push(Line::raw(format!("  {:<14}{}", l.name, l.primary_in)));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);

    technologies(frame, right, gh, view, theme);
}

/// Your profile by tier (what the feed matches), then what you excluded;
/// the selected row tells where it comes from.
fn technologies(
    frame: &mut Frame,
    area: Rect,
    gh: &GitHubState,
    view: &ProjectsView,
    theme: &Theme,
) {
    let rows = gh.stack_rows();
    let block = panel(theme, "Technologies · x excludes or includes", true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "No technologies yet: r syncs and analyzes your repositories.",
                theme.muted(),
            ))
            .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let detail_height = 7.min(inner.height / 2);
    let [list_area, detail_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(detail_height)]).areas(inner);
    let items: Vec<ListItem> = rows.iter().map(|row| stack_item(row, theme)).collect();
    let mut list_state = ListState::default().with_selected(Some(gh.stack_selected));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(theme.selected())
            .highlight_symbol("▌"),
        list_area,
        &mut list_state,
    );
    let mut lines = Vec::new();
    if let Some(row) = rows.get(gh.stack_selected) {
        match (&row.tech, view.stack.tech(&row.id)) {
            (None, _) => lines.push(Line::styled(
                "Left out of the analysis and recommendations; x includes it again.",
                theme.muted(),
            )),
            (Some(t), use_) => {
                let from = match use_ {
                    Some(u) if !u.detected_in.is_empty() => {
                        format!("Detected in {}", short_names(&u.detected_in))
                    }
                    Some(u) => format!(
                        "Only suggested (topic, description or client library) in {}",
                        short_names(&u.inferred_in)
                    ),
                    None if t.kind.is_none() => {
                        format!("Topic of {}", t.projects.join(", "))
                    }
                    None => format!("Language of {}", t.projects.join(", ")),
                };
                lines.push(Line::raw(from));
            }
        }
    }
    let new: Vec<&str> = view
        .stack
        .emerging
        .iter()
        .filter_map(|id| view.stack.tech(id).map(|t| t.name.as_str()))
        .collect();
    if !new.is_empty() {
        lines.push(Line::styled(
            format!("New: {}", new.join(", ")),
            theme.dim(),
        ));
    }
    lines.push(Line::styled(
        "Tiers count repositories, never experience. Repo details show the evidence.",
        theme.dim(),
    ));
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: false }),
        detail_area,
    );
}

fn stack_item(row: &crate::state::github::StackRow, theme: &Theme) -> ListItem<'static> {
    let Some(t) = &row.tech else {
        return ListItem::new(Line::from(vec![
            Span::styled(format!("{:<16}", row.name), theme.dim()),
            Span::styled("excluded", theme.warn()),
        ]));
    };
    let tier_style = match t.tier {
        Tier::Predominant => Style::new().fg(theme.p.green),
        Tier::Recurrent => Style::new().fg(theme.p.aqua),
        _ => theme.muted(),
    };
    let mut spans = vec![
        Span::raw(format!(
            "{:<16}",
            t.name.chars().take(15).collect::<String>()
        )),
        Span::styled(format!("{:<15}", t.tier.label()), tier_style),
        Span::styled(
            format!("{} repo{}", t.repos, if t.repos == 1 { "" } else { "s" }),
            theme.dim(),
        ),
    ];
    if t.active {
        spans.push(Span::styled(" · active", Style::new().fg(theme.p.yellow)));
    }
    ListItem::new(Line::from(spans))
}

fn short_names(repos: &[String]) -> String {
    let names: Vec<&str> = repos
        .iter()
        .take(4)
        .map(|r| r.rsplit('/').next().unwrap_or(r))
        .collect();
    let more = repos.len().saturating_sub(names.len());
    if more > 0 {
        format!("{} +{more}", names.join(", "))
    } else {
        names.join(", ")
    }
}

fn insights(frame: &mut Frame, area: Rect, gh: &GitHubState, view: &ProjectsView, theme: &Theme) {
    let [list_area, detail_area] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(area);
    let block = panel(theme, "Recommendations", true);
    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);
    if view.recommendations.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "Nothing to recommend: no rule found evidence in your repositories.",
                theme.muted(),
            ))
            .wrap(Wrap { trim: true }),
            inner,
        );
        return;
    }
    let items: Vec<ListItem> = view
        .recommendations
        .iter()
        .map(|r| {
            ListItem::new(Line::from(vec![
                Span::styled(format!("{:<15}", r.rule.label()), theme.dim()),
                Span::raw(r.title.clone()),
            ]))
        })
        .collect();
    let mut list_state = ListState::default().with_selected(Some(gh.insight));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(theme.selected())
            .highlight_symbol("▌"),
        inner,
        &mut list_state,
    );
    let block = panel(theme, "Why", false);
    let inner = block.inner(detail_area);
    frame.render_widget(block, detail_area);
    let Some(r) = view.recommendations.get(gh.insight) else {
        return;
    };
    let mut lines = vec![
        Line::styled(r.title.clone(), theme.title().add_modifier(Modifier::BOLD)),
        Line::raw(""),
        Line::styled("Why", theme.muted()),
        Line::raw(r.why.clone()),
        Line::raw(""),
        Line::styled("Evidence", theme.muted()),
    ];
    lines.extend(r.evidence.iter().map(|e| Line::raw(format!("  • {e}"))));
    lines.push(Line::raw(""));
    lines.push(Line::styled("What you could do", theme.muted()));
    lines.push(Line::raw(r.action.clone()));
    lines.push(Line::raw(""));
    let hint = match (&r.search, &r.repo) {
        (Some(link), _) => format!("Enter search Discover for {}", link.text),
        (None, Some(_)) => "Enter or o open the repository on GitHub".into(),
        (None, None) => String::new(),
    };
    lines.push(Line::styled(hint, theme.dim()));
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sparkline_scales_to_the_busiest_week() {
        assert_eq!(sparkline(&[0, 1, 4, 8]), " ▁▄█");
        assert_eq!(sparkline(&[0, 0]), "  ");
        assert_eq!(sparkline(&[]), "");
    }

    #[test]
    fn sync_age_reads_naturally() {
        let now = DateTime::parse_from_rfc3339("2026-12-12T12:00:00Z")
            .unwrap()
            .to_utc();
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now - chrono::Duration::minutes(5), now), "5 min ago");
        assert_eq!(ago(now - chrono::Duration::hours(3), now), "3h ago");
        assert_eq!(ago(now - chrono::Duration::days(4), now), "4d ago");
    }
}
