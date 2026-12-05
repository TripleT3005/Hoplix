use std::sync::Arc;

use hoplix_core::{FileSystem, SortKey, SortOrder};
use iced::{Task, window};

use crate::file_list::ListState;
use crate::session::{Offline, PreviewLayout, SavedTab, Session, TabOrigin, WindowState};
use crate::title_bar;

use super::{Hoplix, LoadState, Message, Page, Pane, Tab, TabId, WindowChange};

// Constants

// Windows reports this position for minimised windows.
const MINIMIZED_POSITION: f32 = -32000.0;

impl Hoplix {
    // Session

    pub(super) fn restore_session(&mut self, session: &Session) -> Task<Message> {
        if let Some(window) = session.window {
            self.window = window;
            self.normal_window = window;
        }
        if let Some(layout) = session.preview {
            self.preview.open = layout.open;
            self.preview.width = layout.width;
        }
        let pane_count = self.settings.layout.pane_count();
        self.panes = (0..pane_count).map(|_| Pane::default()).collect();
        let mut tasks = Vec::new();
        let mut active: Vec<Option<usize>> = vec![None; pane_count];
        for saved in &session.tabs {
            let pane = saved.pane.min(pane_count - 1);
            let opened = match &saved.origin {
                TabOrigin::Local => {
                    let start = Some(saved.path.clone()).filter(|path| !path.is_empty());
                    tasks.push(self.open_local_tab(pane, start));
                    true
                }
                TabOrigin::Site(id) => self.open_offline_tab(pane, id, &saved.path),
                TabOrigin::Direct => false,
            };
            if opened && saved.active {
                active[pane] = Some(self.panes[pane].tabs.len() - 1);
            }
        }
        for (index, pane) in self.panes.iter_mut().enumerate() {
            if let Some(position) = active[index] {
                pane.active = position;
            }
        }
        for pane in 0..pane_count {
            if self.panes[pane].tabs.is_empty() {
                tasks.push(self.open_local_tab(pane, None));
            }
        }
        self.focused_pane = session.focused_pane.min(pane_count - 1);
        Task::batch(tasks)
    }

    fn open_offline_tab(&mut self, pane: usize, site_id: &str, path: &str) -> bool {
        let Some(site) = self.sites.get(site_id).cloned() else {
            return false;
        };
        let Some(target) = self.panes.get_mut(pane) else {
            return false;
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        target.tabs.push(Tab {
            id,
            file_system: Offline::shared(&site.name),
            path: path.to_string(),
            path_input: path.to_string(),
            entries: Vec::new(),
            selection: Vec::new(),
            anchor: None,
            cursor: None,
            state: LoadState::Disconnected,
            sort_key: SortKey::default(),
            sort_order: SortOrder::default(),
            title: Some(site.name.clone()),
            origin: TabOrigin::Site(site.id.clone()),
            viewport: None,
            list: ListState::default(),
            search: None,
            start_path: None,
            request: 0,
        });
        target.active = target.tabs.len() - 1;
        true
    }

    pub(super) fn reconnect_tab(&mut self, id: TabId) -> Task<Message> {
        let Some(TabOrigin::Site(site)) = self.find_origin(id) else {
            return Task::none();
        };
        if let Some((pane, index)) = self.locate(id) {
            self.panes[pane].active = index;
            self.focused_pane = pane;
        }
        self.reconnect = Some((id, site.clone()));
        self.connect_site(&site)
    }

    pub(crate) fn take_reconnect(
        &mut self,
        file_system: &Arc<dyn FileSystem>,
    ) -> Option<Task<Message>> {
        let (id, site) = self.reconnect.take()?;
        if self.connect_form.site.as_deref() != Some(site.as_str()) {
            return None;
        }
        let tab = self.tab_mut(id)?;
        tab.file_system = Arc::clone(file_system);
        tab.state = LoadState::Loading;
        tab.clear_selection();
        let path = tab.path.clone();
        if path.is_empty() {
            let file_system = Arc::clone(file_system);
            return Some(Task::perform(
                async move { file_system.home().await },
                move |result| Message::HomeResolved(id, result),
            ));
        }
        Some(self.navigate(id, path))
    }

    pub(crate) fn set_origin(&mut self, id: TabId, origin: TabOrigin) {
        if let Some(tab) = self.tab_mut(id) {
            tab.origin = origin;
        }
    }

    pub(crate) fn last_tab_id(&self) -> TabId {
        self.next_tab_id - 1
    }

    fn find_origin(&self, id: TabId) -> Option<TabOrigin> {
        self.panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .find(|tab| tab.id == id)
            .map(|tab| tab.origin.clone())
    }

    pub(crate) fn session(&self) -> Session {
        let tabs = self
            .panes
            .iter()
            .enumerate()
            .flat_map(|(pane, target)| {
                target
                    .tabs
                    .iter()
                    .enumerate()
                    .map(move |(index, tab)| SavedTab {
                        pane,
                        origin: tab.origin.clone(),
                        path: tab.path.clone(),
                        active: index == target.active,
                    })
            })
            .collect();
        Session {
            window: Some(WindowState {
                maximized: self.window.maximized,
                ..self.normal_window
            }),
            focused_pane: self.focused_pane,
            preview: Some(PreviewLayout {
                open: self.preview.open,
                width: self.preview.width,
            }),
            tabs,
        }
    }

    pub(super) fn save_session(&mut self) {
        let Some(directory) = &self.config_dir else {
            return;
        };
        let _ = self.session().save(directory);
    }

    pub(super) fn apply_title_bar(&self) -> Task<Message> {
        self.window_id
            .map_or_else(Task::none, |id| title_bar::apply(id, &self.theme()))
    }

    pub(super) fn track_window(&mut self, id: window::Id, event: window::Event) -> Task<Message> {
        match event {
            window::Event::Opened { .. } => {
                self.window_id = Some(id);
                return self.apply_title_bar();
            }
            window::Event::Moved(position) => {
                self.window.x = Some(position.x);
                self.window.y = Some(position.y);
                return settle(id, WindowChange::Moved(position));
            }
            window::Event::Resized(size) => {
                self.window.width = size.width;
                self.window.height = size.height;
                return settle(id, WindowChange::Resized(size));
            }
            window::Event::CloseRequested => {
                return window::is_maximized(id)
                    .map(move |maximized| Message::WindowClosing(id, maximized));
            }
            window::Event::FileHovered(_)
            | window::Event::FileDropped(_)
            | window::Event::FilesHoveredLeft => {
                if self.page == Page::Browser && self.dialog.is_none() {
                    self.file_event(&event);
                } else {
                    self.file_drop = None;
                }
            }
            _ => {}
        }
        Task::none()
    }
}

// Window

impl Hoplix {
    pub(super) fn settle_window(&mut self, change: WindowChange, normal: bool) {
        if !normal {
            return;
        }
        match change {
            WindowChange::Moved(position) if position.x > MINIMIZED_POSITION => {
                self.normal_window.x = Some(position.x);
                self.normal_window.y = Some(position.y);
            }
            WindowChange::Resized(size) if size.width > 0.0 && size.height > 0.0 => {
                self.normal_window.width = size.width;
                self.normal_window.height = size.height;
            }
            _ => {}
        }
    }
}

// Asks whether the window is in its normal state, as the events themselves do not say.
fn settle(id: window::Id, change: WindowChange) -> Task<Message> {
    window::is_maximized(id).then(move |maximized| {
        window::is_minimized(id).map(move |minimized| {
            Message::WindowSettled(change, !maximized && minimized != Some(true))
        })
    })
}
