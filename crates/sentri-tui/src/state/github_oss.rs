//! GitHub › Open Source and Contributions tabs: lists, presets, search,
//! notes and your local choices.
//!
//! Everything shown comes from [`sentri_app::OpenSourceView`] (SQLite).
//! Actions only change SENTRI's database through the runtime; nothing is
//! written to GitHub, and stars are never touched.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_app::keys::KeyAction;
use sentri_app::{OpenSourceView, OssScope, Scored};
use sentri_core::github::contrib::{self, ContribFilter, ContribSort};
use sentri_core::github::oss::{self, OssFilter, OssIs, OssSort};
use sentri_core::github::{Mark, OssRepo, Recommendation, Repo, Rule, Track};

use crate::input::LineInput;

/// What the Open Source list shows (`f` cycles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OssPreset {
    #[default]
    All,
    Following,
    /// A release in the last 30 days.
    Releases,
    /// No push for months, or archived.
    Quiet,
    /// Suggestions about projects instead of the project list.
    Suggestions,
    Ignored,
}

impl OssPreset {
    const ALL: [Self; 6] = [
        Self::All,
        Self::Following,
        Self::Releases,
        Self::Quiet,
        Self::Suggestions,
        Self::Ignored,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Following => "following",
            Self::Releases => "recent releases",
            Self::Quiet => "inactive or archived",
            Self::Suggestions => "suggestions",
            Self::Ignored => "ignored",
        }
    }

    fn next(self) -> Self {
        let i = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// What the Contributions list shows (`f` cycles).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContribPreset {
    /// Open, unassigned, not dismissed.
    #[default]
    Recommended,
    Saved,
    Dismissed,
    /// Every stored issue still open, assigned ones included.
    All,
}

impl ContribPreset {
    const ALL: [Self; 4] = [Self::Recommended, Self::Saved, Self::Dismissed, Self::All];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Recommended => "recommended",
            Self::Saved => "saved",
            Self::Dismissed => "dismissed",
            Self::All => "all open",
        }
    }

    fn next(self) -> Self {
        let i = Self::ALL.iter().position(|p| *p == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

/// A local change the runtime writes to SQLite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Track(Box<Repo>, Option<Track>),
    RepoNote(Box<Repo>, Option<String>),
    Mark(i64, Option<Mark>),
    IssueNote(i64, Option<String>),
}

/// What the tabs ask the runtime (through the section) to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Sync(OssScope),
    Change(Change),
    OpenUrl(String),
    Message(String),
}

/// Whose note is being edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteTarget {
    Repo(Box<Repo>),
    Issue(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteEdit {
    pub target: NoteTarget,
    pub input: LineInput,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OssTabs {
    /// `None` until the first load.
    pub view: Option<Box<OpenSourceView>>,
    pub syncing_projects: bool,
    pub syncing_issues: bool,
    /// The automatic syncs were considered this session.
    pub auto_checked: bool,
    pub repo_selected: usize,
    pub issue_selected: usize,
    pub detail_scroll: u16,
    pub oss_preset: OssPreset,
    pub contrib_preset: ContribPreset,
    pub oss_sort: OssSort,
    pub contrib_sort: ContribSort,
    pub oss_text: String,
    pub contrib_text: String,
    /// The search bar while typing (of the current tab).
    pub input: Option<LineInput>,
    pub note: Option<NoteEdit>,
}

impl OssTabs {
    /// Projects after preset, search and sort. Ignored projects only show
    /// when asked for.
    pub fn repos(&self) -> Vec<&OssRepo> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let preset = match self.oss_preset {
            // Quiet is two activity classes, filtered below.
            OssPreset::All | OssPreset::Suggestions | OssPreset::Quiet => "",
            OssPreset::Following => "is:following",
            OssPreset::Releases => "is:released",
            OssPreset::Ignored => "is:ignored",
        };
        let parsed = OssFilter::parse(&format!("{preset} {}", self.oss_text));
        let show_ignored = parsed.is.contains(&OssIs::Ignored);
        let mut list: Vec<&OssRepo> = view
            .repos
            .iter()
            .filter(|r| show_ignored || !r.ignored())
            .filter(|r| {
                self.oss_preset != OssPreset::Quiet
                    || matches!(
                        r.pulse(view.now),
                        oss::Pulse::Inactive | oss::Pulse::Archived
                    )
            })
            .filter(|r| parsed.matches(r, view.now))
            .collect();
        oss::sort(&mut list, self.oss_sort);
        list
    }

    pub fn suggestions(&self) -> &[Recommendation] {
        self.view.as_ref().map_or(&[], |v| &v.suggestions)
    }

    /// Issues after preset, search and sort.
    pub fn issues(&self) -> Vec<&Scored> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let parsed = ContribFilter::parse(&self.contrib_text);
        let mut list: Vec<&Scored> = view
            .contributions
            .iter()
            .filter(|s| {
                let c = &s.contribution;
                match self.contrib_preset {
                    ContribPreset::Recommended => {
                        contrib::listable(c) && !c.dismissed() && c.issue.assignees == 0
                    }
                    ContribPreset::Saved => c.saved(),
                    ContribPreset::Dismissed => c.dismissed(),
                    ContribPreset::All => {
                        contrib::listable(c) && (!c.dismissed() || parsed.wants_dismissed())
                    }
                }
            })
            .filter(|s| {
                let c = &s.contribution;
                parsed.matches(c, &s.score, view.relation(&c.issue.repo), view.now)
            })
            .collect();
        let mut pairs: Vec<(&sentri_core::github::Contribution, &contrib::Match)> =
            list.iter().map(|s| (&s.contribution, &s.score)).collect();
        contrib::sort(&mut pairs, self.contrib_sort);
        let order: Vec<i64> = pairs.iter().map(|(c, _)| c.issue.id).collect();
        list.sort_by_key(|s| {
            order
                .iter()
                .position(|id| *id == s.contribution.issue.id)
                .unwrap_or(usize::MAX)
        });
        list
    }

    pub fn selected_repo(&self) -> Option<&OssRepo> {
        self.repos().get(self.repo_selected).copied()
    }

    pub fn selected_suggestion(&self) -> Option<&Recommendation> {
        self.suggestions().get(self.repo_selected)
    }

    pub fn selected_issue(&self) -> Option<&Scored> {
        self.issues().get(self.issue_selected).copied()
    }

    /// New data: keeps the selections when still listed.
    pub fn loaded(&mut self, view: OpenSourceView) {
        let repo = self.selected_repo().map(|r| r.repo.id);
        let issue = self.selected_issue().map(|s| s.contribution.issue.id);
        self.view = Some(Box::new(view));
        if self.oss_preset != OssPreset::Suggestions {
            self.repo_selected = repo
                .and_then(|id| self.repos().iter().position(|r| r.repo.id == id))
                .unwrap_or_else(|| self.repo_selected.min(self.rows(true).saturating_sub(1)));
        }
        self.issue_selected = issue
            .and_then(|id| {
                self.issues()
                    .iter()
                    .position(|s| s.contribution.issue.id == id)
            })
            .unwrap_or_else(|| self.issue_selected.min(self.rows(false).saturating_sub(1)));
    }

    fn rows(&self, projects: bool) -> usize {
        if !projects {
            self.issues().len()
        } else if self.oss_preset == OssPreset::Suggestions {
            self.suggestions().len()
        } else {
            self.repos().len()
        }
    }

    fn move_by(&mut self, projects: bool, delta: isize) {
        let last = self.rows(projects).saturating_sub(1);
        let slot = if projects {
            &mut self.repo_selected
        } else {
            &mut self.issue_selected
        };
        *slot = slot.saturating_add_signed(delta).min(last);
        self.detail_scroll = 0;
    }

    fn reset_selection(&mut self, projects: bool) {
        if projects {
            self.repo_selected = 0;
        } else {
            self.issue_selected = 0;
        }
        self.detail_scroll = 0;
    }

    fn text_mut(&mut self, projects: bool) -> &mut String {
        if projects {
            &mut self.oss_text
        } else {
            &mut self.contrib_text
        }
    }

    fn on_note(&mut self, mut edit: NoteEdit, key: KeyEvent) -> Vec<Request> {
        match key.code {
            KeyCode::Esc => vec![Request::Message("Note unchanged".into())],
            KeyCode::Enter => {
                let text = edit.input.value().trim().to_owned();
                let note = Some(text).filter(|t| !t.is_empty());
                let change = match edit.target {
                    NoteTarget::Repo(repo) => Change::RepoNote(repo, note),
                    NoteTarget::Issue(id) => Change::IssueNote(id, note),
                };
                vec![Request::Change(change)]
            }
            _ => {
                edit.input.handle(key);
                self.note = Some(edit);
                Vec::new()
            }
        }
    }

    fn on_search(&mut self, projects: bool, mut input: LineInput, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.text_mut(projects).clear(),
            KeyCode::Enter => {}
            _ => {
                input.handle(key);
                *self.text_mut(projects) = input.value();
                self.input = Some(input);
            }
        }
        self.reset_selection(projects);
    }

    /// Keys of the two tabs (`projects`: Open Source, else Contributions).
    /// `None` lets the key through to the section and global handlers.
    pub fn on_key(
        &mut self,
        projects: bool,
        key: KeyEvent,
        action: Option<KeyAction>,
    ) -> Option<Vec<Request>> {
        if let Some(edit) = self.note.take() {
            return Some(self.on_note(edit, key));
        }
        if let Some(input) = self.input.take() {
            self.on_search(projects, input, key);
            return Some(Vec::new());
        }
        let none = Some(Vec::new());
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_by(projects, 1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(projects, -1),
            KeyCode::PageDown => self.move_by(projects, 10),
            KeyCode::PageUp => self.move_by(projects, -10),
            KeyCode::Char('g') | KeyCode::Home => self.move_by(projects, isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.move_by(projects, isize::MAX / 2),
            KeyCode::Char('J') => self.detail_scroll = self.detail_scroll.saturating_add(3),
            KeyCode::Char('K') => self.detail_scroll = self.detail_scroll.saturating_sub(3),
            KeyCode::Esc if !self.text_mut(projects).is_empty() => {
                self.text_mut(projects).clear();
                self.reset_selection(projects);
            }
            KeyCode::Enter => return Some(self.enter(projects)),
            _ => return self.on_action(projects, action?),
        }
        none
    }

    fn on_action(&mut self, projects: bool, action: KeyAction) -> Option<Vec<Request>> {
        let message = |text: String| Some(vec![Request::Message(text)]);
        match action {
            KeyAction::Search => {
                let text = self.text_mut(projects).clone();
                self.input = Some(LineInput::with_value(&text));
                Some(Vec::new())
            }
            KeyAction::Sort => {
                let label = if projects {
                    self.oss_sort = self.oss_sort.next();
                    self.oss_sort.label()
                } else {
                    self.contrib_sort = self.contrib_sort.next();
                    self.contrib_sort.label()
                };
                self.reset_selection(projects);
                message(format!("Sort: {label}"))
            }
            KeyAction::Filters => {
                let label = if projects {
                    self.oss_preset = self.oss_preset.next();
                    self.oss_preset.label()
                } else {
                    self.contrib_preset = self.contrib_preset.next();
                    self.contrib_preset.label()
                };
                self.reset_selection(projects);
                message(format!("Showing: {label}"))
            }
            KeyAction::ClearFilters => {
                self.text_mut(projects).clear();
                if projects {
                    self.oss_preset = OssPreset::All;
                } else {
                    self.contrib_preset = ContribPreset::Recommended;
                }
                self.reset_selection(projects);
                Some(Vec::new())
            }
            KeyAction::Reload => Some(vec![Request::Sync(if projects {
                OssScope::Projects
            } else {
                OssScope::Contributions
            })]),
            KeyAction::Open => Some(self.open(projects)),
            KeyAction::Save => Some(self.save(projects)),
            KeyAction::Dismiss => Some(self.dismiss(projects)),
            KeyAction::Edit => Some(self.edit_note(projects)),
            KeyAction::Palette
            | KeyAction::Help
            | KeyAction::Quit
            | KeyAction::Collect
            | KeyAction::AddLink => None,
            _ => Some(Vec::new()),
        }
    }

    fn suggestions_shown(&self, projects: bool) -> bool {
        projects && self.oss_preset == OssPreset::Suggestions
    }

    fn open(&self, projects: bool) -> Vec<Request> {
        let url = if self.suggestions_shown(projects) {
            self.selected_suggestion()
                .and_then(|s| s.repo.as_deref())
                .map(|r| format!("https://github.com/{r}"))
        } else if projects {
            self.selected_repo().map(|r| r.repo.html_url.clone())
        } else {
            self.selected_issue()
                .map(|s| s.contribution.issue.url.clone())
        };
        match url.filter(|u| u.starts_with("https://github.com/")) {
            Some(url) => vec![Request::OpenUrl(url)],
            None => Vec::new(),
        }
    }

    /// Enter: a project shows its issues; a suggestion about issues shows
    /// them, others open the project; an issue opens on GitHub.
    fn enter(&mut self, projects: bool) -> Vec<Request> {
        if !projects {
            return self.open(false);
        }
        let repo = if self.suggestions_shown(true) {
            let Some(s) = self.selected_suggestion() else {
                return Vec::new();
            };
            if !matches!(s.rule, Rule::Contribute | Rule::Explore) {
                return self.open(true);
            }
            s.repo.clone()
        } else {
            self.selected_repo().map(|r| r.repo.full_name.clone())
        };
        let Some(repo) = repo else {
            return Vec::new();
        };
        self.contrib_text = format!("repo:{repo}");
        self.contrib_preset = ContribPreset::All;
        self.issue_selected = 0;
        vec![Request::Message(format!(
            "Contributions for {repo} · t to switch tabs"
        ))]
    }

    fn save(&self, projects: bool) -> Vec<Request> {
        if projects {
            let Some(r) = self
                .selected_repo()
                .filter(|_| !self.suggestions_shown(true))
            else {
                return Vec::new();
            };
            let track = (!r.following()).then_some(Track::Following);
            vec![Request::Change(Change::Track(
                Box::new(r.repo.clone()),
                track,
            ))]
        } else {
            let Some(s) = self.selected_issue() else {
                return Vec::new();
            };
            let mark = (!s.contribution.saved()).then_some(Mark::Saved);
            vec![Request::Change(Change::Mark(s.contribution.issue.id, mark))]
        }
    }

    fn dismiss(&self, projects: bool) -> Vec<Request> {
        if projects {
            let Some(r) = self
                .selected_repo()
                .filter(|_| !self.suggestions_shown(true))
            else {
                return Vec::new();
            };
            let track = (!r.ignored()).then_some(Track::Ignored);
            vec![Request::Change(Change::Track(
                Box::new(r.repo.clone()),
                track,
            ))]
        } else {
            let Some(s) = self.selected_issue() else {
                return Vec::new();
            };
            let mark = (!s.contribution.dismissed()).then_some(Mark::Dismissed);
            vec![Request::Change(Change::Mark(s.contribution.issue.id, mark))]
        }
    }

    fn edit_note(&mut self, projects: bool) -> Vec<Request> {
        let (target, current) = if projects {
            let Some(r) = self
                .selected_repo()
                .filter(|_| !self.suggestions_shown(true))
            else {
                return Vec::new();
            };
            (
                NoteTarget::Repo(Box::new(r.repo.clone())),
                r.tracking.note.clone(),
            )
        } else {
            let Some(s) = self.selected_issue() else {
                return Vec::new();
            };
            (
                NoteTarget::Issue(s.contribution.issue.id),
                s.contribution.mark.note.clone(),
            )
        };
        self.note = Some(NoteEdit {
            target,
            input: LineInput::with_value(current.as_deref().unwrap_or("")),
        });
        vec![Request::Message(
            "Note: Enter saves (empty clears) · Esc cancels".into(),
        )]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Duration, Utc};
    use ratatui::crossterm::event::KeyModifiers;
    use sentri_core::github::contrib::{Factor, Match};
    use sentri_core::github::{Contribution, Issue, IssueMark, Tracking};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn repo(id: i64, name: &str, pushed: i64, track: Option<Track>) -> OssRepo {
        OssRepo {
            repo: Repo {
                id,
                name: name.rsplit('/').next().unwrap().into(),
                full_name: name.into(),
                html_url: format!("https://github.com/{name}"),
                pushed_at: Some(now() - Duration::days(pushed)),
                ..Repo::default()
            },
            starred: true,
            tracking: Tracking {
                track,
                ..Tracking::default()
            },
            ..OssRepo::default()
        }
    }

    fn scored(id: i64, repo: &str, points: i32, mark: Option<Mark>) -> Scored {
        Scored {
            contribution: Contribution {
                issue: Issue {
                    id,
                    number: id.unsigned_abs(),
                    repo: repo.into(),
                    title: format!("issue {id}"),
                    url: format!("https://github.com/{repo}/issues/{id}"),
                    open: true,
                    updated_at: Some(now()),
                    ..Issue::default()
                },
                mark: IssueMark {
                    mark,
                    ..IssueMark::default()
                },
                ..Contribution::default()
            },
            score: Match {
                points,
                factors: vec![Factor {
                    points,
                    text: "Rust".into(),
                }],
                ..Match::default()
            },
        }
    }

    fn tabs() -> OssTabs {
        let mut t = OssTabs::default();
        t.loaded(OpenSourceView {
            account: Some("me".into()),
            repos: vec![
                repo(1, "a/active", 1, Some(Track::Following)),
                repo(2, "b/quiet", 400, None),
                repo(3, "c/hidden", 2, Some(Track::Ignored)),
            ],
            contributions: vec![
                scored(10, "a/active", 20, None),
                scored(11, "b/quiet", 50, None),
                scored(12, "b/quiet", 5, Some(Mark::Dismissed)),
            ],
            suggestions: vec![Recommendation {
                rule: Rule::Contribute,
                title: "Contribute to b/quiet".into(),
                why: "x".into(),
                evidence: vec![],
                action: "y".into(),
                repo: Some("b/quiet".into()),
                search: None,
                techs: vec![],
                activity: None,
            }],
            now: now(),
            ..OpenSourceView::default()
        });
        t
    }

    fn repo_names(t: &OssTabs) -> Vec<String> {
        t.repos().iter().map(|r| r.repo.full_name.clone()).collect()
    }

    fn issue_ids(t: &OssTabs) -> Vec<i64> {
        t.issues().iter().map(|s| s.contribution.issue.id).collect()
    }

    #[test]
    fn presets_hide_ignored_projects_and_dismissed_issues() {
        let mut t = tabs();
        assert_eq!(repo_names(&t), ["a/active", "b/quiet"], "ignored hidden");
        t.on_key(true, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert_eq!(repo_names(&t), ["a/active"], "following");
        for _ in 0..2 {
            t.on_key(true, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        }
        assert_eq!(t.oss_preset, OssPreset::Quiet);
        assert_eq!(repo_names(&t), ["b/quiet"]);
        t.on_key(true, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        t.on_key(true, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert_eq!(repo_names(&t), ["c/hidden"], "ignored on request");

        assert_eq!(issue_ids(&t), [11, 10], "best match first");
        t.on_key(false, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert!(issue_ids(&t).is_empty(), "nothing saved");
        t.on_key(false, key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert_eq!(issue_ids(&t), [12]);
    }

    #[test]
    fn save_dismiss_and_notes_become_local_changes() {
        let mut t = tabs();
        let follow = t.on_key(true, key(KeyCode::Char('s')), Some(KeyAction::Save));
        assert!(
            matches!(
                follow.as_deref(),
                Some([Request::Change(Change::Track(r, None))]) if r.id == 1
            ),
            "s on a followed project unfollows"
        );
        t.on_key(true, key(KeyCode::Char('j')), None);
        let ignore = t.on_key(true, key(KeyCode::Char('d')), Some(KeyAction::Dismiss));
        assert!(matches!(
            ignore.as_deref(),
            Some([Request::Change(Change::Track(r, Some(Track::Ignored)))]) if r.id == 2
        ));
        assert_eq!(
            t.on_key(false, key(KeyCode::Char('s')), Some(KeyAction::Save)),
            Some(vec![Request::Change(Change::Mark(11, Some(Mark::Saved)))])
        );
        t.on_key(false, key(KeyCode::Char('E')), Some(KeyAction::Edit));
        assert!(t.note.is_some());
        for c in "ask first".chars() {
            t.on_key(false, key(KeyCode::Char(c)), None);
        }
        assert_eq!(
            t.on_key(false, key(KeyCode::Enter), None),
            Some(vec![Request::Change(Change::IssueNote(
                11,
                Some("ask first".into())
            ))])
        );
        assert!(t.note.is_none());
        assert_eq!(
            t.on_key(false, key(KeyCode::Char('r')), Some(KeyAction::Reload)),
            Some(vec![Request::Sync(OssScope::Contributions)])
        );
        assert_eq!(
            t.on_key(false, key(KeyCode::Char('o')), Some(KeyAction::Open)),
            Some(vec![Request::OpenUrl(
                "https://github.com/b/quiet/issues/11".into()
            )])
        );
    }

    #[test]
    fn search_and_enter_lead_from_projects_to_their_issues() {
        let mut t = tabs();
        t.on_key(false, key(KeyCode::Char('/')), Some(KeyAction::Search));
        for c in "repo:a/active".chars() {
            t.on_key(false, key(KeyCode::Char(c)), None);
        }
        assert_eq!(issue_ids(&t), [10]);
        t.on_key(false, key(KeyCode::Enter), None);
        t.on_key(false, key(KeyCode::Esc), None);
        assert_eq!(issue_ids(&t), [11, 10], "Esc clears the search");

        // A suggestion about issues jumps to them.
        t.oss_preset = OssPreset::Suggestions;
        t.on_key(true, key(KeyCode::Enter), None);
        assert_eq!(t.contrib_text, "repo:b/quiet");
        assert_eq!(issue_ids(&t), [11], "dismissed stays hidden");
        // Item keys do nothing on suggestions; global keys pass through.
        assert_eq!(
            t.on_key(true, key(KeyCode::Char('s')), Some(KeyAction::Save)),
            Some(vec![])
        );
        assert_eq!(
            t.on_key(true, key(KeyCode::Char('q')), Some(KeyAction::Quit)),
            None
        );
    }
}
