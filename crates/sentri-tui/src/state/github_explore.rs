//! GitHub › Explore tab: projects to discover, in four lists.
//!
//! Everything comes from [`OpenSourceView::picks`] (SQLite); following and
//! ignoring reuse the local changes of the Open Source tab.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use sentri_app::keys::KeyAction;
use sentri_app::{OpenSourceView, OssScope};
use sentri_core::github::explore::{self, List};
use sentri_core::github::oss::OssFilter;
use sentri_core::github::{Pick, Track};

use super::github_oss::{Change, Request};
use crate::input::LineInput;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExploreTab {
    pub syncing: bool,
    pub list: List,
    pub selected: usize,
    pub detail_scroll: u16,
    pub text: String,
    /// The search bar while typing.
    pub input: Option<LineInput>,
}

impl ExploreTab {
    /// The current list after the search.
    pub fn picks<'a>(&self, view: Option<&'a OpenSourceView>) -> Vec<&'a Pick> {
        let Some(view) = view else {
            return Vec::new();
        };
        let mut list = explore::list(&view.picks, self.list);
        if !self.text.is_empty() {
            let parsed = OssFilter::parse(&self.text);
            list.retain(|p| parsed.matches(&p.repo, view.now));
        }
        list
    }

    pub fn selected<'a>(&self, view: Option<&'a OpenSourceView>) -> Option<&'a Pick> {
        self.picks(view).get(self.selected).copied()
    }

    /// New data: stays on the same project when it is still listed.
    pub fn keep(&mut self, before: Option<&str>, view: Option<&OpenSourceView>) {
        let list = self.picks(view);
        self.selected = before
            .and_then(|name| list.iter().position(|p| p.repo.repo.full_name == name))
            .unwrap_or_else(|| self.selected.min(list.len().saturating_sub(1)));
    }

    fn top(&mut self) {
        self.selected = 0;
        self.detail_scroll = 0;
    }

    fn move_by(&mut self, view: Option<&OpenSourceView>, delta: isize) {
        let last = self.picks(view).len().saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.detail_scroll = 0;
    }

    fn on_search(&mut self, mut input: LineInput, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.text.clear(),
            KeyCode::Enter => {}
            _ => {
                input.handle(key);
                self.text = input.value();
                self.input = Some(input);
            }
        }
        self.top();
    }

    /// `None` lets the key through to the section and global handlers.
    pub fn on_key(
        &mut self,
        view: Option<&OpenSourceView>,
        key: KeyEvent,
        action: Option<KeyAction>,
    ) -> Option<Vec<Request>> {
        if let Some(input) = self.input.take() {
            self.on_search(input, key);
            return Some(Vec::new());
        }
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.move_by(view, 1),
            KeyCode::Char('k') | KeyCode::Up => self.move_by(view, -1),
            KeyCode::PageDown => self.move_by(view, 10),
            KeyCode::PageUp => self.move_by(view, -10),
            KeyCode::Char('g') | KeyCode::Home => self.move_by(view, isize::MIN / 2),
            KeyCode::Char('G') | KeyCode::End => self.move_by(view, isize::MAX / 2),
            KeyCode::Char('J') => self.detail_scroll = self.detail_scroll.saturating_add(3),
            KeyCode::Char('K') => self.detail_scroll = self.detail_scroll.saturating_sub(3),
            KeyCode::Esc if !self.text.is_empty() => {
                self.text.clear();
                self.top();
            }
            KeyCode::Enter => return Some(self.open(view)),
            _ => return self.on_action(view, action?),
        }
        Some(Vec::new())
    }

    fn on_action(
        &mut self,
        view: Option<&OpenSourceView>,
        action: KeyAction,
    ) -> Option<Vec<Request>> {
        match action {
            KeyAction::Search => self.input = Some(LineInput::with_value(&self.text)),
            KeyAction::Filters => {
                self.list = self.list.next();
                self.top();
                return Some(vec![Request::Message(format!(
                    "{}: {}",
                    self.list.label(),
                    self.list.order()
                ))]);
            }
            KeyAction::ClearFilters => {
                self.text.clear();
                self.list = List::default();
                self.top();
            }
            KeyAction::Reload => return Some(vec![Request::Sync(OssScope::Explore)]),
            KeyAction::Open => return Some(self.open(view)),
            KeyAction::Save => return Some(self.track(view, Track::Following)),
            KeyAction::Dismiss => return Some(self.track(view, Track::Ignored)),
            KeyAction::Palette
            | KeyAction::Help
            | KeyAction::Quit
            | KeyAction::Collect
            | KeyAction::AddLink => return None,
            _ => {}
        }
        Some(Vec::new())
    }

    fn open(&self, view: Option<&OpenSourceView>) -> Vec<Request> {
        self.selected(view)
            .map(|p| p.repo.repo.html_url.clone())
            .filter(|u| u.starts_with("https://github.com/"))
            .map(Request::OpenUrl)
            .into_iter()
            .collect()
    }

    /// Follows or ignores the project, or undoes it.
    fn track(&self, view: Option<&OpenSourceView>, track: Track) -> Vec<Request> {
        self.selected(view)
            .map(|p| {
                let wanted = (p.repo.tracking.track != Some(track)).then_some(track);
                Request::Change(Change::Track(Box::new(p.repo.repo.clone()), wanted))
            })
            .into_iter()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;
    use sentri_core::github::{OssRepo, Repo};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn pick(name: &str, language: &str, week: Option<u64>, points: i32) -> Pick {
        let mut p = Pick {
            repo: OssRepo {
                repo: Repo {
                    full_name: name.into(),
                    html_url: format!("https://github.com/{name}"),
                    language: Some(language.into()),
                    ..Repo::default()
                },
                ..OssRepo::default()
            },
            week,
            ..Pick::default()
        };
        p.score.points = points;
        p.score.tech_match = points > 0;
        p
    }

    fn view() -> OpenSourceView {
        OpenSourceView {
            picks: vec![
                pick("a/hot", "Go", Some(900), 0),
                pick("a/fits", "Rust", Some(100), 60),
                pick("a/quiet", "Rust", None, 30),
            ],
            ..OpenSourceView::default()
        }
    }

    fn names(tab: &ExploreTab, view: &OpenSourceView) -> Vec<String> {
        tab.picks(Some(view))
            .iter()
            .map(|p| p.repo.repo.full_name.clone())
            .collect()
    }

    #[test]
    fn filters_key_goes_through_the_lists_and_search_narrows_them() {
        let view = view();
        let mut tab = ExploreTab::default();
        assert_eq!(names(&tab, &view), ["a/fits", "a/quiet"]);
        tab.on_key(Some(&view), key(KeyCode::Char('j')), None);
        let shown = tab.on_key(
            Some(&view),
            key(KeyCode::Char('f')),
            Some(KeyAction::Filters),
        );
        assert!(matches!(
            shown.as_deref(),
            Some([Request::Message(m)]) if m.starts_with("This week")
        ));
        assert_eq!(names(&tab, &view), ["a/hot", "a/fits"]);
        assert_eq!(tab.selected, 0, "a new list starts at the top");
        tab.on_key(
            Some(&view),
            key(KeyCode::Char('/')),
            Some(KeyAction::Search),
        );
        for c in "lang:rust".chars() {
            tab.on_key(Some(&view), key(KeyCode::Char(c)), None);
        }
        assert_eq!(names(&tab, &view), ["a/fits"]);
        tab.on_key(Some(&view), key(KeyCode::Enter), None);
        assert_eq!(
            tab.on_key(Some(&view), key(KeyCode::Enter), None),
            Some(vec![Request::OpenUrl("https://github.com/a/fits".into())])
        );
    }

    #[test]
    fn follow_ignore_and_sync_reuse_the_open_source_requests() {
        let view = view();
        let mut tab = ExploreTab::default();
        let follow = tab.on_key(Some(&view), key(KeyCode::Char('s')), Some(KeyAction::Save));
        assert!(matches!(
            follow.as_deref(),
            Some([Request::Change(Change::Track(r, Some(Track::Following)))])
                if r.full_name == "a/fits"
        ));
        assert_eq!(
            tab.on_key(
                Some(&view),
                key(KeyCode::Char('r')),
                Some(KeyAction::Reload)
            ),
            Some(vec![Request::Sync(OssScope::Explore)])
        );
        assert_eq!(
            tab.on_key(Some(&view), key(KeyCode::Char('q')), Some(KeyAction::Quit)),
            None
        );
        // Without data no key panics.
        let mut empty = ExploreTab::default();
        for code in [KeyCode::Down, KeyCode::Enter, KeyCode::End] {
            assert_eq!(empty.on_key(None, key(code), None), Some(vec![]));
        }
    }
}
