//! GitHub › Open Source and Contributions: a one-line summary, a list and
//! the selected item's details. Drawn from the stored view only.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{List, ListItem, ListState, Paragraph, Wrap};
use sentri_app::{OpenSourceView, ResourceSync, Scored};
use sentri_core::github::contrib;
use sentri_core::github::oss::{self, Pulse};
use sentri_core::github::{OssRepo, Recommendation};

use super::github::{ago, sparkline};
use super::widgets::panel;
use crate::state::State;
use crate::state::github_oss::{ContribPreset, NoteTarget, OssPreset, OssTabs};
use crate::theme::Theme;

/// The summary line and the tab body.
pub fn render(
    frame: &mut Frame,
    overview: Rect,
    body: Rect,
    state: &State,
    projects: bool,
    theme: &Theme,
) {
    let tabs = &state.github.oss;
    let Some(view) = tabs.view.as_deref() else {
        frame.render_widget(
            Paragraph::new(Span::styled("Loading…", theme.muted())),
            body,
        );
        return;
    };
    frame.render_widget(
        Paragraph::new(summary_line(tabs, view, projects, theme)),
        overview,
    );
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
    if projects {
        if tabs.oss_preset == OssPreset::Suggestions {
            suggestions(frame, list_area, detail_area, tabs, theme);
        } else {
            repo_list(frame, list_area, tabs, view, theme);
            let block = panel(theme, "Project", false);
            let inner = block.inner(detail_area);
            frame.render_widget(block, detail_area);
            if let Some(r) = tabs.selected_repo() {
                let lines = repo_detail(r, tabs, view, theme);
                frame.render_widget(
                    Paragraph::new(lines)
                        .wrap(Wrap { trim: false })
                        .scroll((tabs.detail_scroll, 0)),
                    inner,
                );
            }
        }
    } else {
        issue_list(frame, list_area, tabs, view, theme);
        let block = panel(theme, "Issue", false);
        let inner = block.inner(detail_area);
        frame.render_widget(block, detail_area);
        if let Some(s) = tabs.selected_issue() {
            let lines = issue_detail(s, tabs, view, theme);
            frame.render_widget(
                Paragraph::new(lines)
                    .wrap(Wrap { trim: false })
                    .scroll((tabs.detail_scroll, 0)),
                inner,
            );
        }
    }
}

pub(super) fn no_username(frame: &mut Frame, area: Rect, theme: &Theme) {
    let text = vec![
        Line::styled("No GitHub username configured.", theme.title()),
        Line::styled(
            "Set it in Settings to find projects for you and read the ones you star \
             (public data, read-only). Nothing is requested until you do.",
            theme.muted(),
        ),
    ];
    frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), area);
}

pub(super) fn sync_spans(
    sync: &ResourceSync,
    running: bool,
    now: DateTime<Utc>,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let mut spans = vec![Span::styled(
        sync.synced_at.map_or_else(
            || "  never synced · r syncs".to_owned(),
            |t| format!("  synced {}", ago(t, now)),
        ),
        theme.muted(),
    )];
    if running {
        spans.push(Span::styled("  ⟳ syncing", theme.warn()));
    } else if let Some(reset) = sync.exhausted_until(now) {
        spans.push(Span::styled(
            format!("  quota spent · retry after {}", reset.format("%H:%M UTC")),
            theme.bad(),
        ));
    } else if sync.consecutive_failures > 0 {
        let retry = sync
            .next_attempt_at
            .filter(|t| *t > now)
            .map(|t| format!(" (retry after {})", t.format("%H:%M UTC")))
            .unwrap_or_default();
        spans.push(Span::styled(
            format!("  last sync failed{retry}"),
            theme.bad(),
        ));
    }
    spans
}

fn summary_line(
    tabs: &OssTabs,
    view: &OpenSourceView,
    projects: bool,
    theme: &Theme,
) -> Line<'static> {
    let now = view.now;
    let mut spans = Vec::new();
    if projects {
        let starred = view.repos.iter().filter(|r| r.starred).count();
        let following = view.repos.iter().filter(|r| r.following()).count();
        let released = view
            .repos
            .iter()
            .filter(|r| !r.ignored())
            .filter(|r| {
                r.activity
                    .as_ref()
                    .and_then(|a| a.latest_release())
                    .and_then(|x| x.published_at)
                    .is_some_and(|t| now - t <= chrono::Duration::days(oss::NEW_RELEASE_DAYS))
            })
            .count();
        let quiet = view
            .repos
            .iter()
            .filter(|r| matches!(r.pulse(now), Pulse::Inactive | Pulse::Archived))
            .count();
        spans.push(Span::styled(
            format!(
                "{starred} starred · {following} following · {released} new releases · \
                 {quiet} quiet or archived"
            ),
            theme.accent(),
        ));
        spans.extend(sync_spans(
            &view.stars_sync,
            tabs.syncing_projects,
            now,
            theme,
        ));
    } else {
        let open = view
            .contributions
            .iter()
            .filter(|s| contrib::listable(&s.contribution) && !s.contribution.dismissed())
            .count();
        let saved = view
            .contributions
            .iter()
            .filter(|s| s.contribution.saved())
            .count();
        spans.push(Span::styled(
            format!("{open} open issues · {saved} saved"),
            theme.accent(),
        ));
        if view.profile.is_empty() {
            spans.push(Span::styled(
                "  no profile yet: sync My Projects",
                theme.warn(),
            ));
        }
        spans.extend(sync_spans(
            &view.issues_sync,
            tabs.syncing_issues,
            now,
            theme,
        ));
        if let (Some(left), Some(limit)) =
            (view.issues_sync.rate_remaining, view.issues_sync.rate_limit)
        {
            spans.push(Span::styled(
                format!(" · search {left}/{limit}"),
                theme.dim(),
            ));
        }
    }
    if let (Some(left), Some(limit)) = (view.core.rate_remaining, view.core.rate_limit) {
        spans.push(Span::styled(
            format!(" · quota {left}/{limit}"),
            theme.dim(),
        ));
    }
    if !view.token.present() {
        spans.push(Span::styled(" · no token: 60/h", theme.dim()));
    }
    Line::from(spans)
}

fn pulse_glyph(pulse: Pulse, theme: &Theme) -> Span<'static> {
    match pulse {
        Pulse::VeryActive => Span::styled("◉ ", theme.good()),
        Pulse::Active => Span::styled("● ", theme.good()),
        Pulse::Occasional => Span::styled("◐ ", theme.warn()),
        Pulse::Inactive => Span::styled("○ ", theme.muted()),
        Pulse::Archived => Span::styled("▪ ", theme.muted()),
    }
}

fn search_title(tabs: &OssTabs, text: &str, title: &mut String) {
    if let Some(input) = &tabs.input {
        let _ = write!(title, " · /{}▏", input.value());
    } else if !text.is_empty() {
        let _ = write!(title, " · /{text}");
    }
}

pub(super) fn empty(frame: &mut Frame, area: Rect, text: &str, theme: &Theme) {
    frame.render_widget(
        Paragraph::new(Span::styled(text.to_owned(), theme.muted())).wrap(Wrap { trim: true }),
        area,
    );
}

fn repo_item(r: &OssRepo, now: DateTime<Utc>, width: usize, theme: &Theme) -> ListItem<'static> {
    let mut first = vec![
        pulse_glyph(r.pulse(now), theme),
        Span::styled(
            r.repo.full_name.clone(),
            Style::new().add_modifier(Modifier::BOLD),
        ),
    ];
    if r.following() {
        first.push(Span::styled(" following", theme.good()));
    }
    if r.ignored() {
        first.push(Span::styled(" ignored", theme.muted()));
    }
    if !r.starred {
        first.push(Span::styled(" not starred", theme.dim()));
    }
    if r.tracking.note.is_some() {
        first.push(Span::styled(" ✎", theme.accent()));
    }
    let mut facts = Vec::new();
    if let Some(lang) = &r.repo.language {
        facts.push(lang.clone());
    }
    facts.push(format!("★ {}", r.repo.stars));
    if let Some(rel) = r.activity.as_ref().and_then(|a| a.latest_release()) {
        facts.push(rel.tag.clone());
    }
    first.push(Span::styled(
        format!("  {}", facts.join(" · ")),
        theme.dim(),
    ));
    let second: String = oss::activity_line(r, now)
        .chars()
        .take(width.saturating_sub(4))
        .collect();
    ListItem::new(vec![
        Line::from(first),
        Line::styled(format!("  {second}"), theme.muted()),
    ])
}

fn repo_list(frame: &mut Frame, area: Rect, tabs: &OssTabs, view: &OpenSourceView, theme: &Theme) {
    let visible = tabs.repos();
    let mut title = format!(
        "Projects {}/{} · {} · sort: {}",
        visible.len(),
        view.repos.len(),
        tabs.oss_preset.label(),
        tabs.oss_sort.label()
    );
    search_title(tabs, &tabs.oss_text, &mut title);
    let block = panel(theme, &title, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if visible.is_empty() {
        let text = if view.repos.is_empty() {
            "No starred project stored yet. Press r to read your public stars \
             (read-only; your stars are never changed). The Explore tab (T) finds \
             projects for you."
        } else {
            "No project matches. f cycles presets, Esc clears the search."
        };
        empty(frame, inner, text, theme);
        return;
    }
    let width = usize::from(inner.width);
    let items: Vec<ListItem> = visible
        .iter()
        .map(|r| repo_item(r, view.now, width, theme))
        .collect();
    let mut list_state = ListState::default().with_selected(Some(tabs.repo_selected));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(theme.selected())
            .highlight_symbol("▌"),
        inner,
        &mut list_state,
    );
}

pub(super) fn field(label: &str, value: impl Into<String>, theme: &Theme) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{label:<11}"), theme.muted()),
        Span::raw(value.into()),
    ])
}

pub(super) fn date(t: Option<DateTime<Utc>>, now: DateTime<Utc>) -> String {
    t.map_or_else(
        || "—".into(),
        |t| format!("{} ({})", t.format("%Y-%m-%d"), oss::ago(t, now)),
    )
}

fn note_lines(
    tabs: &OssTabs,
    target: impl Fn(&NoteTarget) -> bool,
    note: Option<&str>,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let mut lines = vec![Line::raw(""), Line::styled("Your note", theme.muted())];
    match &tabs.note {
        Some(edit) if target(&edit.target) => lines.push(Line::from(vec![
            Span::raw(edit.input.value()),
            Span::styled("▏  Enter saves · Esc cancels", theme.dim()),
        ])),
        _ => lines.push(Line::raw(
            note.map_or_else(|| "— (E to write one)".to_owned(), str::to_owned),
        )),
    }
    lines
}

fn repo_detail(
    r: &OssRepo,
    tabs: &OssTabs,
    view: &OpenSourceView,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let now = view.now;
    let repo = &r.repo;
    let pulse = r.pulse(now);
    let mut lines = vec![
        Line::styled(
            repo.full_name.clone(),
            theme.title().add_modifier(Modifier::BOLD),
        ),
        Line::styled(repo.description.clone().unwrap_or_default(), theme.muted()),
        Line::raw(""),
        Line::from(vec![
            pulse_glyph(pulse, theme),
            Span::raw(pulse.label()),
            Span::styled(format!("  {}", pulse.criteria()), theme.dim()),
        ]),
        field(
            "language",
            repo.language.clone().unwrap_or_else(|| "—".into()),
            theme,
        ),
    ];
    if !repo.topics.is_empty() {
        lines.push(field("topics", repo.topics.join(", "), theme));
    }
    lines.push(field(
        "counts",
        format!(
            "★ {} · {} forks · {} open issues and PRs",
            repo.stars, repo.forks, repo.open_issues
        ),
        theme,
    ));
    lines.push(field(
        "license",
        repo.license.clone().unwrap_or_else(|| "none stated".into()),
        theme,
    ));
    lines.push(field("pushed", date(repo.pushed_at, now), theme));
    lines.push(field("updated", date(repo.updated_at, now), theme));
    lines.push(field("created", date(repo.created_at, now), theme));
    let mut state = vec![if repo.private { "private" } else { "public" }];
    if repo.archived {
        state.push("archived");
    }
    if r.starred {
        state.push("starred");
    } else if r.unstarred_since.is_some() {
        state.push("star removed");
    }
    lines.push(field("state", state.join(" · "), theme));
    if let Some(t) = r.starred_at {
        lines.push(field("starred", date(Some(t), now), theme));
    }
    lines.extend(activity_lines(r, now, theme));
    let techs = oss::matching_techs(repo, &view.profile);
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "Matches your stack (coincidence, not experience)",
        theme.muted(),
    ));
    lines.push(Line::raw(if techs.is_empty() {
        "—".to_owned()
    } else {
        techs.join(", ")
    }));
    let issues = view
        .contributions
        .iter()
        .filter(|s| {
            s.contribution
                .issue
                .repo
                .eq_ignore_ascii_case(&repo.full_name)
        })
        .filter(|s| contrib::listable(&s.contribution) && !s.contribution.dismissed())
        .count();
    lines.push(field(
        "issues",
        format!("{issues} open for contributors found · Enter lists them"),
        theme,
    ));
    let tracking = match (r.following(), r.ignored()) {
        (true, _) => "following (s stops)",
        (_, true) => "ignored (d restores)",
        _ => "not tracked (s follows, d ignores)",
    };
    lines.push(field("tracking", tracking, theme));
    let id = repo.id;
    lines.extend(note_lines(
        tabs,
        |t| matches!(t, NoteTarget::Repo(x) if x.id == id),
        r.tracking.note.as_deref(),
        theme,
    ));
    lines.push(Line::raw(""));
    lines.push(Line::styled(repo.html_url.clone(), theme.accent()));
    lines
}

fn activity_lines(r: &OssRepo, now: DateTime<Utc>, theme: &Theme) -> Vec<Line<'static>> {
    let mut lines = vec![Line::raw(""), Line::styled("Activity", theme.muted())];
    let Some(a) = &r.activity else {
        lines.push(Line::raw("not checked yet (r syncs)"));
        return lines;
    };
    if r.activity_stale() {
        lines.push(Line::styled(
            "pushed since the last check; refreshed on the next sync",
            theme.dim(),
        ));
    }
    if let Some(weeks) = &a.weekly_commits {
        let recent: Vec<u32> = weeks.iter().rev().take(12).rev().copied().collect();
        lines.push(field(
            "commits",
            format!(
                "{} in 4 weeks · {} in 12 weeks  {}",
                a.commits_in(4).unwrap_or(0),
                a.commits_in(12).unwrap_or(0),
                sparkline(&recent)
            ),
            theme,
        ));
    } else {
        lines.push(field("commits", "statistics not available yet", theme));
    }
    if let Some(recent) = &a.recent {
        let bound = if recent.capped { "at least " } else { "" };
        lines.push(field(
            &format!("{}d", recent.days),
            format!(
                "{bound}{} issues opened, {} closed · {} PRs opened, {} merged · {} people",
                recent.issues_opened,
                recent.issues_closed,
                recent.pulls_opened,
                recent.pulls_merged,
                recent.people
            ),
            theme,
        ));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled("Releases", theme.muted()));
    if a.releases.is_empty() {
        lines.push(Line::raw(
            "none published (not a sign of abandonment by itself)",
        ));
    }
    for (i, rel) in a.releases.iter().take(5).enumerate() {
        let mut spans = vec![Span::styled(
            rel.tag.clone(),
            if i == 0 { theme.good() } else { Style::new() },
        )];
        if let Some(t) = rel.published_at {
            spans.push(Span::styled(
                format!("  {} ({})", t.format("%Y-%m-%d"), oss::ago(t, now)),
                theme.dim(),
            ));
        }
        if rel.prerelease {
            spans.push(Span::styled("  pre-release", theme.warn()));
        }
        if i == 0 && !rel.prerelease {
            spans.push(Span::styled("  latest", theme.dim()));
        }
        lines.push(Line::from(spans));
        if i == 0 {
            if let Some(name) = rel.name.as_ref().filter(|n| **n != rel.tag) {
                lines.push(Line::raw(format!("  {name}")));
            }
            if let Some(summary) = &rel.summary {
                lines.push(Line::styled(format!("  {summary}"), theme.muted()));
            }
            if let Some(url) = &rel.url {
                lines.push(Line::styled(format!("  {url}"), theme.dim()));
            }
        }
    }
    if let Some(c) = oss::cadence(&a.releases) {
        lines.push(field(
            "cadence",
            format!(
                "a release every ~{} days (median of {} releases)",
                c.median_days, c.releases
            ),
            theme,
        ));
    }
    lines
}

fn suggestions(
    frame: &mut Frame,
    list_area: Rect,
    detail_area: Rect,
    tabs: &OssTabs,
    theme: &Theme,
) {
    let list = tabs.suggestions();
    let title = format!("Suggestions {}", list.len());
    let block = panel(theme, &title, true);
    let inner = block.inner(list_area);
    frame.render_widget(block, list_area);
    if list.is_empty() {
        empty(
            frame,
            inner,
            "No suggestion: no rule found evidence in your stars and issues yet.",
            theme,
        );
    } else {
        let items: Vec<ListItem> = list
            .iter()
            .map(|r| {
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{:<12}", r.rule.label()), theme.dim()),
                    Span::raw(r.title.clone()),
                ]))
            })
            .collect();
        let mut list_state = ListState::default().with_selected(Some(tabs.repo_selected));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_style(theme.selected())
                .highlight_symbol("▌"),
            inner,
            &mut list_state,
        );
    }
    let block = panel(theme, "Why", false);
    let inner = block.inner(detail_area);
    frame.render_widget(block, detail_area);
    if let Some(r) = tabs.selected_suggestion() {
        frame.render_widget(
            Paragraph::new(suggestion_lines(r, theme))
                .wrap(Wrap { trim: false })
                .scroll((tabs.detail_scroll, 0)),
            inner,
        );
    }
}

fn suggestion_lines(r: &Recommendation, theme: &Theme) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::styled(r.title.clone(), theme.title().add_modifier(Modifier::BOLD)),
        Line::raw(""),
        Line::styled("Why", theme.muted()),
        Line::raw(r.why.clone()),
        Line::raw(""),
        Line::styled("Evidence", theme.muted()),
    ];
    lines.extend(r.evidence.iter().map(|e| Line::raw(format!("  • {e}"))));
    if !r.techs.is_empty() {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Your technologies", theme.muted()));
        lines.push(Line::raw(r.techs.join(", ")));
    }
    if let Some(a) = &r.activity {
        lines.push(Line::raw(""));
        lines.push(Line::styled("Activity observed", theme.muted()));
        lines.push(Line::raw(a.clone()));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled("What you could do", theme.muted()));
    lines.push(Line::raw(r.action.clone()));
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        "Popularity is shown, never used as a reason. Enter acts · o opens",
        theme.dim(),
    ));
    lines
}

fn issue_item(s: &Scored, now: DateTime<Utc>, theme: &Theme) -> ListItem<'static> {
    let c = &s.contribution;
    let i = &c.issue;
    let mut first = vec![
        Span::styled(format!("{:>3} ", s.score.points), theme.accent()),
        Span::styled(i.title.clone(), Style::new().add_modifier(Modifier::BOLD)),
    ];
    if c.saved() {
        first.push(Span::styled(" ♥", theme.good()));
    }
    if c.dismissed() {
        first.push(Span::styled(" dismissed", theme.muted()));
    }
    if !i.open {
        first.push(Span::styled(" closed", theme.bad()));
    }
    if c.mark.note.is_some() {
        first.push(Span::styled(" ✎", theme.accent()));
    }
    let mut second = vec![format!("{}#{}", i.repo, i.number)];
    second.extend(c.kinds().iter().map(|k| k.label().to_owned()));
    if let Some(t) = i.created_at {
        second.push(oss::ago(t, now));
    }
    if i.assignees > 0 {
        second.push("assigned".into());
    }
    ListItem::new(vec![
        Line::from(first),
        Line::styled(format!("    {}", second.join(" · ")), theme.muted()),
    ])
}

fn issue_list(frame: &mut Frame, area: Rect, tabs: &OssTabs, view: &OpenSourceView, theme: &Theme) {
    let visible = tabs.issues();
    let mut title = format!(
        "Issues {} · {} · sort: {}",
        visible.len(),
        tabs.contrib_preset.label(),
        tabs.contrib_sort.label()
    );
    search_title(tabs, &tabs.contrib_text, &mut title);
    let block = panel(theme, &title, true);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if visible.is_empty() {
        let text = if view.contributions.is_empty() {
            "No issue stored yet. Press r to search good first issues and help wanted \
             issues that match your stack (read-only; SENTRI never comments or opens \
             anything for you)."
        } else if tabs.contrib_preset == ContribPreset::Saved {
            "Nothing saved yet: s saves the selected issue."
        } else {
            "No issue matches. f cycles presets, Esc clears the search."
        };
        empty(frame, inner, text, theme);
        return;
    }
    let items: Vec<ListItem> = visible
        .iter()
        .map(|s| issue_item(s, view.now, theme))
        .collect();
    let mut list_state = ListState::default().with_selected(Some(tabs.issue_selected));
    frame.render_stateful_widget(
        List::new(items)
            .highlight_style(theme.selected())
            .highlight_symbol("▌"),
        inner,
        &mut list_state,
    );
}

fn issue_detail(
    s: &Scored,
    tabs: &OssTabs,
    view: &OpenSourceView,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let now = view.now;
    let c = &s.contribution;
    let i = &c.issue;
    let mut lines = vec![
        Line::styled(i.title.clone(), theme.title().add_modifier(Modifier::BOLD)),
        Line::styled(format!("{}#{}", i.repo, i.number), theme.muted()),
        Line::raw(""),
        field("labels", i.labels.join(", "), theme),
        field("opened", date(i.created_at, now), theme),
        field("updated", date(i.updated_at, now), theme),
        field("comments", i.comments.to_string(), theme),
        field(
            "assigned",
            if i.assignees == 0 {
                "no one".to_owned()
            } else {
                format!("{} people", i.assignees)
            },
            theme,
        ),
        field(
            "state",
            if i.open { "open" } else { "closed" }.to_owned(),
            theme,
        ),
    ];
    if let Some(repo) = &c.repo {
        let pulse = oss::Pulse::of(repo, None, now);
        lines.push(field(
            "project",
            format!(
                "{} · {} · ★ {}",
                repo.language.as_deref().unwrap_or("—"),
                pulse.label(),
                repo.stars
            ),
            theme,
        ));
    } else if let Some(lang) = &c.language {
        lines.push(field(
            "language",
            format!("{lang} (from the search)"),
            theme,
        ));
    }
    if let Some(excerpt) = &i.excerpt {
        lines.push(Line::raw(""));
        lines.push(Line::styled(excerpt.clone(), theme.muted()));
    }
    lines.push(Line::raw(""));
    lines.push(Line::styled(
        format!("Why it fits · {} points", s.score.points),
        theme.muted(),
    ));
    for f in &s.score.factors {
        lines.push(Line::from(vec![
            Span::styled(format!("{:>+4} ", f.points), theme.accent()),
            Span::raw(f.text.clone()),
        ]));
    }
    for n in &s.score.notes {
        lines.push(Line::styled(format!("     {n}"), theme.dim()));
    }
    lines.push(Line::styled(
        "Fixed points for reasons above; not a difficulty or acceptance estimate.",
        theme.dim(),
    ));
    let id = i.id;
    lines.extend(note_lines(
        tabs,
        |t| matches!(t, NoteTarget::Issue(x) if *x == id),
        c.mark.note.as_deref(),
        theme,
    ));
    lines.push(Line::raw(""));
    lines.push(Line::styled(i.url.clone(), theme.accent()));
    lines
}
