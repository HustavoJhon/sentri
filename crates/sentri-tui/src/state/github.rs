//! GitHub section: My Projects (repositories, stack, insights), Explore
//! (see [`super::github_explore`]), Open Source and Contributions (see
//! [`super::github_oss`]).
//!
//! Everything shown comes from views read from SQLite; the network is only
//! used by syncs the runtime runs in the background (`r`, or automatically
//! when the data is old).

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_app::ProjectsView;
use sentri_app::keys::KeyAction;
use sentri_core::github::{Activity, Project, RepoFilter, RepoSort, SearchLink, filter};

use super::github_explore::ExploreTab;
use super::github_oss::{self, OssTabs};
use crate::input::LineInput;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Repos,
    Stack,
    Insights,
    Explore,
    OpenSource,
    Contributions,
}

impl Tab {
    pub const ALL: [Self; 6] = [
        Self::Repos,
        Self::Stack,
        Self::Insights,
        Self::Explore,
        Self::OpenSource,
        Self::Contributions,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Repos => "Repos",
            Self::Stack => "Stack",
            Self::Insights => "Insights",
            Self::Explore => "Explore",
            Self::OpenSource => "Open Source",
            Self::Contributions => "Contributions",
        }
    }

    /// Tabs of My Projects (the others look at projects of other people).
    pub const fn my_projects(self) -> bool {
        matches!(self, Self::Repos | Self::Stack | Self::Insights)
    }

    fn step(self, delta: isize) -> Self {
        let len = Self::ALL.len();
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(i + len).saturating_add_signed(delta) % len]
    }
}

/// What the section asks the runtime (or the rest of the state) to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Sync with GitHub now (`r`).
    Sync,
    OpenUrl(String),
    /// Run a search in Discover (from an insight or `Tab` in the search bar).
    Search(SearchLink),
    Message(String),
    /// From the Explore, Open Source and Contributions tabs.
    Oss(github_oss::Request),
    /// An Open Source tab opened for the first time this session: sync
    /// what is due.
    OssAutoSync,
    /// Leave a repository or technology out of the analysis (`x`), or
    /// bring it back.
    Exclude {
        kind: sentri_app::ExclusionKind,
        key: String,
        exclude: bool,
    },
}

/// One row of the Stack tab: a technology of your profile or one you
/// excluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackRow {
    pub id: String,
    pub name: String,
    /// `None` when excluded.
    pub tech: Option<sentri_core::github::ProfileTech>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GitHubState {
    pub tab: Tab,
    /// `None` until the first load.
    pub view: Option<Box<ProjectsView>>,
    pub syncing: bool,
    /// The automatic sync was considered this session.
    pub auto_checked: bool,
    /// Selected repository (in the filtered list) and insight.
    pub selected: usize,
    pub insight: usize,
    /// Selected row of the Stack tab.
    pub stack_selected: usize,
    pub detail_scroll: u16,
    pub sort: RepoSort,
    /// Only repositories in this state (`f` cycles).
    pub state: Option<Activity>,
    /// Search text (the feed's syntax plus `is:`).
    pub text: String,
    /// The search bar while typing.
    pub input: Option<LineInput>,
    /// Open Source and Contributions, and the data of the three tabs.
    pub oss: OssTabs,
    pub explore: ExploreTab,
}

impl GitHubState {
    /// Repositories after search, state filter and sort.
    pub fn visible(&self) -> Vec<&Project> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let parsed = RepoFilter::parse(&self.text);
        let mut list: Vec<&Project> = view
            .projects
            .iter()
            .filter(|p| parsed.matches(p, view.now))
            .filter(|p| {
                self.state
                    .is_none_or(|s| Activity::of(&p.repo, view.now) == s)
            })
            .collect();
        filter::sort(&mut list, self.sort);
        list
    }

    pub fn selected_project(&self) -> Option<&Project> {
        self.visible().get(self.selected).copied()
    }

    /// The Stack tab: your profile by tier, then what you excluded.
    pub fn stack_rows(&self) -> Vec<StackRow> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let mut rows: Vec<StackRow> = view
            .profile
            .techs
            .iter()
            .map(|t| StackRow {
                id: t.id.clone(),
                name: t.name.clone(),
                tech: Some(t.clone()),
            })
            .collect();
        rows.extend(view.exclusions.techs.iter().map(|id| {
            StackRow {
                id: id.clone(),
                name: sentri_core::github::tech::lookup(id)
                    .map_or_else(|| id.clone(), |t| t.name.to_owned()),
                tech: None,
            }
        }));
        rows
    }

    /// `x`: excludes the selected repository or technology, or includes it
    /// again.
    fn toggle_exclusion(&self) -> Vec<Request> {
        let Some(view) = &self.view else {
            return Vec::new();
        };
        let (kind, key, excluded) = match self.tab {
            Tab::Repos => {
                let Some(p) = self.selected_project() else {
                    return Vec::new();
                };
                let name = p.repo.full_name.clone();
                let excluded = view.exclusions.excludes_repo(&name);
                (sentri_app::ExclusionKind::Repo, name, excluded)
            }
            Tab::Stack => {
                let Some(row) = self.stack_rows().into_iter().nth(self.stack_selected) else {
                    return Vec::new();
                };
                (sentri_app::ExclusionKind::Tech, row.id, row.tech.is_none())
            }
            _ => return Vec::new(),
        };
        vec![Request::Exclude {
            kind,
            key,
            exclude: !excluded,
        }]
    }

    pub fn selected_insight(&self) -> Option<&sentri_core::github::Recommendation> {
        self.view.as_ref()?.recommendations.get(self.insight)
    }

    /// New data: keeps the selected repository when it is still listed.
    pub fn loaded(&mut self, view: ProjectsView) {
        let keep = self.selected_project().map(|p| p.repo.id);
        self.view = Some(Box::new(view));
        self.selected = keep
            .and_then(|id| self.visible().iter().position(|p| p.repo.id == id))
            .unwrap_or(0);
        let insights = self.view.as_ref().map_or(0, |v| v.recommendations.len());
        self.insight = self.insight.min(insights.saturating_sub(1));
        self.stack_selected = self
            .stack_selected
            .min(self.stack_rows().len().saturating_sub(1));
    }

    /// New data of Explore, Open Source and Contributions.
    pub fn oss_loaded(&mut self, view: sentri_app::OpenSourceView) {
        let before = self
            .explore
            .selected(self.oss.view.as_deref())
            .map(|p| p.repo.repo.full_name.clone());
        self.oss.loaded(view);
        self.explore
            .keep(before.as_deref(), self.oss.view.as_deref());
    }

    fn rows(&self) -> usize {
        match self.tab {
            Tab::Repos => self.visible().len(),
            Tab::Insights => self.view.as_ref().map_or(0, |v| v.recommendations.len()),
            Tab::Stack => self.stack_rows().len(),
            _ => 0,
        }
    }

    fn move_by(&mut self, delta: isize) {
        let last = self.rows().saturating_sub(1);
        let slot = match self.tab {
            Tab::Insights => &mut self.insight,
            Tab::Stack => &mut self.stack_selected,
            _ => &mut self.selected,
        };
        *slot = slot.saturating_add_signed(delta).min(last);
        self.detail_scroll = 0;
    }

    /// Keys while the search bar is open: every key is the section's.
    fn on_input(&mut self, mut input: LineInput, key: KeyEvent) -> Vec<Request> {
        match key.code {
            KeyCode::Esc => {
                self.text.clear();
                self.selected = 0;
            }
            KeyCode::Enter => {}
            KeyCode::Tab => {
                // Hand the text to the global search.
                let text = input.value().trim().to_owned();
                self.text.clear();
                if !text.is_empty() {
                    return vec![Request::Search(SearchLink {
                        text,
                        kinds: Vec::new(),
                    })];
                }
            }
            _ => {
                input.handle(key);
                self.text = input.value();
                self.selected = 0;
                self.input = Some(input);
            }
        }
        Vec::new()
    }

    /// Moves through the current list or scrolls the detail; `false` when
    /// the key is not a move.
    fn navigate(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Char('j') | KeyCode::Down => {
                self.move_by(1);
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.move_by(-1);
            }
            KeyCode::PageDown => {
                self.move_by(10);
            }
            KeyCode::PageUp => {
                self.move_by(-10);
            }
            KeyCode::Char('g') | KeyCode::Home => {
                self.move_by(isize::MIN / 2);
            }
            KeyCode::Char('G') | KeyCode::End => {
                self.move_by(isize::MAX / 2);
            }
            KeyCode::Char('J') => {
                self.detail_scroll = self.detail_scroll.saturating_add(3);
            }
            KeyCode::Char('K') => {
                self.detail_scroll = self.detail_scroll.saturating_sub(3);
            }
            _ => return false,
        }
        true
    }

    /// Keys of the section. `None` lets the global handler see the key
    /// (section switching, palette, help, quit…).
    pub fn on_key(&mut self, key: KeyEvent, action: Option<KeyAction>) -> Option<Vec<Request>> {
        if let Some(input) = self.input.take() {
            return Some(self.on_input(input, key));
        }
        let typing =
            self.oss.input.is_some() || self.oss.note.is_some() || self.explore.input.is_some();
        match key.code {
            KeyCode::Char('t') if !typing => return Some(self.switch_tab(1)),
            KeyCode::Char('T') if !typing => return Some(self.switch_tab(-1)),
            _ => {}
        }
        if self.tab == Tab::Explore {
            let requests = self.explore.on_key(self.oss.view.as_deref(), key, action)?;
            return Some(requests.into_iter().map(Request::Oss).collect());
        }
        if !self.tab.my_projects() {
            let projects = self.tab == Tab::OpenSource;
            let requests = self.oss.on_key(projects, key, action)?;
            return Some(requests.into_iter().map(Request::Oss).collect());
        }
        let none = Some(Vec::new());
        if self.navigate(key.code) {
            return none;
        }
        match key.code {
            KeyCode::Esc if !self.text.is_empty() || self.state.is_some() => {
                self.text.clear();
                self.state = None;
                self.selected = 0;
                return none;
            }
            KeyCode::Enter if self.tab == Tab::Insights => return Some(self.follow_insight()),
            KeyCode::Char('x') if matches!(self.tab, Tab::Repos | Tab::Stack) => {
                return Some(self.toggle_exclusion());
            }
            _ => {}
        }
        match action? {
            KeyAction::Search => {
                self.tab = Tab::Repos;
                self.input = Some(LineInput::with_value(&self.text));
                none
            }
            KeyAction::Sort => {
                self.sort = self.sort.next();
                self.selected = 0;
                Some(vec![Request::Message(format!(
                    "Sort: {}",
                    self.sort.label()
                ))])
            }
            KeyAction::Filters => {
                self.state = match self.state {
                    None => Some(Activity::Active),
                    Some(s) => Activity::ALL
                        .iter()
                        .position(|a| *a == s)
                        .and_then(|i| Activity::ALL.get(i + 1))
                        .copied(),
                };
                self.selected = 0;
                let label = self.state.map_or("all", Activity::label);
                Some(vec![Request::Message(format!("Showing: {label}"))])
            }
            KeyAction::ClearFilters => {
                self.text.clear();
                self.state = None;
                self.selected = 0;
                none
            }
            KeyAction::Reload => Some(vec![Request::Sync]),
            KeyAction::Open => Some(self.open_selected()),
            // Global actions keep working here.
            KeyAction::Palette
            | KeyAction::Help
            | KeyAction::Quit
            | KeyAction::Collect
            | KeyAction::AddLink => None,
            // Item actions (like, save…) have no repository meaning.
            _ => none,
        }
    }

    fn switch_tab(&mut self, delta: isize) -> Vec<Request> {
        self.tab = self.tab.step(delta);
        self.oss.detail_scroll = 0;
        self.explore.detail_scroll = 0;
        if !self.tab.my_projects() && !self.oss.auto_checked {
            self.oss.auto_checked = true;
            return vec![Request::OssAutoSync];
        }
        Vec::new()
    }

    fn open_selected(&self) -> Vec<Request> {
        let url = match self.tab {
            Tab::Insights => self.selected_insight().and_then(|r| {
                let repo = r.repo.as_deref()?;
                self.view
                    .as_ref()?
                    .projects
                    .iter()
                    .find(|p| p.repo.full_name == repo)
                    .map(|p| p.repo.html_url.clone())
            }),
            _ => self.selected_project().map(|p| p.repo.html_url.clone()),
        };
        match url.filter(|u| u.starts_with("https://")) {
            Some(url) => vec![Request::OpenUrl(url)],
            None => Vec::new(),
        }
    }

    fn follow_insight(&self) -> Vec<Request> {
        match self.selected_insight().map(|r| r.search.clone()) {
            Some(Some(link)) => vec![Request::Search(link)],
            Some(None) => self.open_selected(),
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Duration, Utc};
    use ratatui::crossterm::event::KeyModifiers;
    use sentri_core::github::{Recommendation, Repo, Rule};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-12T00:00:00Z")
            .unwrap()
            .to_utc()
    }

    fn project(id: i64, name: &str, pushed: i64, stars: u64) -> Project {
        Project {
            repo: Repo {
                id,
                name: name.into(),
                full_name: format!("me/{name}"),
                html_url: format!("https://github.com/me/{name}"),
                pushed_at: Some(now() - Duration::days(pushed)),
                stars,
                ..Repo::default()
            },
            ..Project::default()
        }
    }

    fn state() -> GitHubState {
        let mut s = GitHubState::default();
        s.loaded(ProjectsView {
            account: Some("me".into()),
            projects: vec![
                project(1, "alpha", 1, 1),
                project(2, "beta", 100, 9),
                project(3, "gamma", 400, 5),
            ],
            recommendations: vec![Recommendation {
                rule: Rule::Recurrent,
                title: "Rust is recurrent".into(),
                why: "x".into(),
                evidence: vec!["y".into()],
                action: "z".into(),
                repo: None,
                search: Some(SearchLink {
                    text: "tech:\"Rust\"".into(),
                    kinds: vec![],
                }),
                techs: vec![],
                activity: None,
            }],
            now: now(),
            ..ProjectsView::default()
        });
        s
    }

    fn names(s: &GitHubState) -> Vec<String> {
        s.visible().iter().map(|p| p.repo.name.clone()).collect()
    }

    #[test]
    fn tabs_cycle_with_t_and_shift_t() {
        let mut s = state();
        assert_eq!(s.on_key(key(KeyCode::Char('t')), None), Some(vec![]));
        assert_eq!(s.tab, Tab::Stack);
        s.on_key(key(KeyCode::Char('T')), None);
        assert_eq!(
            s.on_key(key(KeyCode::Char('T')), None),
            Some(vec![Request::OssAutoSync]),
            "the first visit to Open Source tabs syncs what is due"
        );
        assert_eq!(s.tab, Tab::Contributions, "wraps around");
        assert!(!s.tab.my_projects());
        assert_eq!(
            s.on_key(key(KeyCode::Char('T')), None),
            Some(vec![]),
            "once"
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('r')), Some(KeyAction::Reload)),
            Some(vec![Request::Oss(github_oss::Request::Sync(
                sentri_app::OssScope::Projects
            ))]),
            "r syncs the tab's own scope"
        );
    }

    #[test]
    fn search_sort_and_state_filter() {
        let mut s = state();
        assert_eq!(names(&s), ["alpha", "beta", "gamma"], "activity, then push");
        s.on_key(key(KeyCode::Char('S')), Some(KeyAction::Sort));
        s.on_key(key(KeyCode::Char('S')), Some(KeyAction::Sort));
        assert_eq!(s.sort, RepoSort::Stars);
        assert_eq!(names(&s), ["beta", "gamma", "alpha"]);

        s.on_key(key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert_eq!(names(&s), ["alpha"], "active only");
        s.on_key(key(KeyCode::Char('f')), Some(KeyAction::Filters));
        assert_eq!(names(&s), ["beta"], "occasional");
        s.on_key(key(KeyCode::Esc), None);
        assert_eq!(s.state, None);

        s.on_key(key(KeyCode::Char('/')), Some(KeyAction::Search));
        assert!(s.input.is_some());
        for c in "gam".chars() {
            s.on_key(key(KeyCode::Char(c)), None);
        }
        assert_eq!(names(&s), ["gamma"], "filters while typing");
        s.on_key(key(KeyCode::Enter), None);
        assert!(s.input.is_none());
        assert_eq!(s.text, "gam", "Enter keeps the search");
        s.on_key(key(KeyCode::Char('/')), Some(KeyAction::Search));
        let handed = s.on_key(key(KeyCode::Tab), None).unwrap();
        assert_eq!(
            handed,
            [Request::Search(SearchLink {
                text: "gam".into(),
                kinds: vec![]
            })],
            "Tab sends the text to the global search"
        );
    }

    #[test]
    fn actions_map_to_requests_and_item_keys_do_nothing() {
        let mut s = state();
        assert_eq!(
            s.on_key(key(KeyCode::Char('r')), Some(KeyAction::Reload)),
            Some(vec![Request::Sync])
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('o')), Some(KeyAction::Open)),
            Some(vec![Request::OpenUrl("https://github.com/me/alpha".into())])
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('l')), Some(KeyAction::Like)),
            Some(vec![])
        );
        assert_eq!(
            s.on_key(key(KeyCode::Char('q')), Some(KeyAction::Quit)),
            None
        );
        assert_eq!(s.on_key(key(KeyCode::Tab), None), None, "section switching");
        s.tab = Tab::Insights;
        let follow = s.on_key(key(KeyCode::Enter), None).unwrap();
        assert!(matches!(&follow[..], [Request::Search(link)] if link.text == "tech:\"Rust\""));
    }

    #[test]
    fn reload_keeps_the_selected_repository() {
        let mut s = state();
        s.on_key(key(KeyCode::Char('j')), None);
        assert_eq!(s.selected_project().unwrap().repo.name, "beta");
        let mut view = (**s.view.as_ref().unwrap()).clone();
        view.projects.insert(0, project(9, "new", 0, 0));
        s.loaded(view);
        assert_eq!(s.selected_project().unwrap().repo.name, "beta");
        s.on_key(key(KeyCode::Char('G')), None);
        assert_eq!(s.selected_project().unwrap().repo.name, "gamma");
        s.on_key(key(KeyCode::Char('g')), None);
        assert_eq!(s.selected, 0);
    }

    #[test]
    fn x_excludes_the_selected_repository_or_technology_and_includes_it_back() {
        use sentri_core::github::{Exclusions, Repo, TechProfile};
        let now = chrono::Utc::now();
        let project = Project {
            repo: Repo {
                id: 1,
                name: "sentri".into(),
                full_name: "me/sentri".into(),
                language: Some("Rust".into()),
                ..Repo::default()
            },
            ..Project::default()
        };
        let profile =
            TechProfile::build(std::slice::from_ref(&project), &Exclusions::default(), now);
        let mut s = GitHubState::default();
        s.loaded(ProjectsView {
            projects: vec![project],
            profile,
            now,
            ..ProjectsView::default()
        });
        let x = KeyEvent::from(KeyCode::Char('x'));
        assert_eq!(
            s.on_key(x, None),
            Some(vec![Request::Exclude {
                kind: sentri_app::ExclusionKind::Repo,
                key: "me/sentri".into(),
                exclude: true,
            }])
        );
        s.tab = Tab::Stack;
        assert_eq!(s.stack_rows()[0].id, "rust");
        assert_eq!(
            s.on_key(x, None),
            Some(vec![Request::Exclude {
                kind: sentri_app::ExclusionKind::Tech,
                key: "rust".into(),
                exclude: true,
            }])
        );
        // Once excluded, the row stays listed and x brings it back.
        let mut view = (**s.view.as_ref().unwrap()).clone();
        view.profile = TechProfile::default();
        view.exclusions.techs.insert("rust".into());
        s.loaded(view);
        assert_eq!(s.stack_rows()[0].tech, None);
        assert_eq!(
            s.on_key(x, None),
            Some(vec![Request::Exclude {
                kind: sentri_app::ExclusionKind::Tech,
                key: "rust".into(),
                exclude: false,
            }])
        );
    }
}
