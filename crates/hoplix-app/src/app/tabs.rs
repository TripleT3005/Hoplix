use std::collections::HashSet;
use std::sync::Arc;

use hoplix_core::{Entry, Error, FileSystem, is_safe_name, sort_entries};
use iced::Task;

use crate::session::TabOrigin;

use super::{Hoplix, LoadState, Message, Tab, TabId, is_absolute};

impl Hoplix {
    // Tabs

    pub(crate) fn open_local_tab(&mut self, pane: usize, start: Option<String>) -> Task<Message> {
        self.open_tab(pane, Arc::clone(&self.services.local), None, start)
    }

    pub(crate) fn open_tab(
        &mut self,
        pane: usize,
        file_system: Arc<dyn FileSystem>,
        title: Option<String>,
        start: Option<String>,
    ) -> Task<Message> {
        let Some(target) = self.panes.get_mut(pane) else {
            return Task::none();
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let origin = if file_system.is_remote() {
            TabOrigin::Direct
        } else {
            TabOrigin::Local
        };
        target.tabs.push(Tab {
            title,
            start_path: start,
            ..Tab::new(id, Arc::clone(&file_system), origin, LoadState::Loading)
        });
        target.active = target.tabs.len() - 1;
        self.focused_pane = pane;
        Task::perform(async move { file_system.home().await }, move |result| {
            Message::HomeResolved(id, result)
        })
    }

    pub(crate) fn close_tab(&mut self, id: TabId) -> Task<Message> {
        let Some((pane, index)) = self.locate(id) else {
            return Task::none();
        };
        let target = &mut self.panes[pane];
        let tab = target.tabs.remove(index);
        if target.active > index || target.active >= target.tabs.len() {
            target.active = target.active.saturating_sub(1);
        }
        self.stop_edits_for_tab(id);
        self.store.connections.remove(&id);
        self.stop_search(id);
        let file_system = tab.file_system;
        Task::future(async move { file_system.close().await }).discard()
    }

    pub(super) fn resolve_home(
        &mut self,
        id: TabId,
        result: Result<String, Error>,
    ) -> Task<Message> {
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        let fallback = if tab.file_system.is_remote() || !cfg!(windows) {
            "/"
        } else {
            "C:\\"
        };
        let home = result.unwrap_or_else(|_| fallback.to_string());
        let path = match tab.start_path.take() {
            Some(start) if is_absolute(&start) => start,
            Some(start) => tab.file_system.join(&home, &start),
            None => home,
        };
        self.navigate(id, path)
    }

    pub(crate) fn refresh(&mut self, id: TabId) -> Task<Message> {
        let Some(path) = self.tab_mut(id).map(|tab| tab.path.clone()) else {
            return Task::none();
        };
        self.navigate(id, path)
    }

    // Automatic refreshes, for example after each finished transfer, keep at most one listing
    // running and one waiting per tab instead of starting a new one each time.
    pub(crate) fn relist(&mut self, id: TabId) -> Task<Message> {
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        if tab.state == LoadState::Loading {
            tab.relist_pending = true;
            return Task::none();
        }
        self.refresh(id)
    }

    pub(super) fn take_pending_relist(&mut self, id: TabId, request: u64) -> bool {
        self.tab_mut(id)
            .filter(|tab| tab.request == request)
            .is_some_and(|tab| std::mem::take(&mut tab.relist_pending))
    }

    pub(crate) fn navigate(&mut self, id: TabId, path: String) -> Task<Message> {
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        tab.request += 1;
        tab.relist_pending = false;
        tab.state = LoadState::Loading;
        tab.list.step = None;
        let request = tab.request;
        let file_system = Arc::clone(&tab.file_system);
        Task::perform(
            async move {
                let result = file_system.list(&path).await;
                (path, result)
            },
            move |(path, result)| Message::Listed(id, request, path, result),
        )
    }

    pub(super) fn finish_listing(
        &mut self,
        id: TabId,
        request: u64,
        path: String,
        result: Result<Vec<Entry>, Error>,
    ) -> Option<(usize, usize)> {
        let tab = self.tab_mut(id).filter(|tab| tab.request == request)?;
        match result {
            Ok(mut entries) => {
                entries.retain(|entry| is_safe_name(&entry.name));
                sort_entries(&mut entries, tab.sort_key, tab.sort_order);
                tab.path_input.clone_from(&path);
                if tab.path != path {
                    tab.clear_selection();
                    tab.arrive();
                    tab.set_filter(String::new());
                    tab.search = None;
                } else {
                    let names: HashSet<&str> = tab
                        .selected_entries()
                        .iter()
                        .map(|entry| entry.name.as_str())
                        .collect();
                    let selection = entries
                        .iter()
                        .enumerate()
                        .filter(|(_, entry)| names.contains(entry.name.as_str()))
                        .map(|(index, _)| index)
                        .collect();
                    let cursor = tab.cursor.map(|index| {
                        tab.entries
                            .get(index)
                            .and_then(|old| entries.iter().position(|entry| entry.name == old.name))
                            .unwrap_or_else(|| index.min(entries.len().saturating_sub(1)))
                    });
                    tab.selection = selection;
                    tab.cursor = cursor.filter(|_| !entries.is_empty());
                    tab.anchor = tab.selection.first().copied();
                }
                tab.entries = entries;
                tab.path = path;
                tab.state = LoadState::Ready;
                tab.reveal_pending()
            }
            Err(error) => {
                tab.relist_pending = false;
                tab.forget_pending();
                tab.path_input.clone_from(&tab.path);
                tab.state = LoadState::Failed(error);
                None
            }
        }
    }
}
