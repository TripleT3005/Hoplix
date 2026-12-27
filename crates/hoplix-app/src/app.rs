use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use std::collections::{HashMap, HashSet, VecDeque};

use hoplix_core::{
    BOOKMARKS_FILE, Bookmarks, BoxFuture, Conflict, ConflictDecision, ConnectionOptions,
    ConnectionParams, Entry, Error, ErrorKind, FileSystem, HostAddress, HostKeyTrust, JobId,
    JobSnapshot, Keyring, KnownSites, LocalFileSystem, Moved, RecentList, Route, SITES_FILE,
    SecretBackend, SharedPrompter, SiteList, SortKey, SortOrder, SyncEndpoint, TransferEvent,
    TransferQueue, TrustStore, Vault, config_dir, is_valid_name, remove_recursive, sort_entries,
};
use iced::advanced::widget::{operate, operation::focusable};
use iced::keyboard::{Key, Modifiers};
use iced::theme::Mode;
use iced::widget::scrollable::Viewport;
use iced::{Element, Point, Size, Subscription, Task, Theme, window};

use crate::appearance::{AccentEditor, AccentMessage};
use crate::batch_rename::{BatchRenameDialog, BatchRenameMessage};
use crate::commands::{Action, Palette};
use crate::compare::{CompareMessage, CompareState, SyncDialog};
use crate::connect_form::{ConnectForm, Field};
use crate::context_menu::{ContextMessage, ContextState, ContextTarget};
use crate::edits::{Closing, EditMessage, Edits, Opener};
use crate::file_drop::FileDrop;
use crate::file_list::{BookmarksDialog, ListMessage, ListState};
use crate::folder_chooser::{ChooserMessage, FolderChooser};
use crate::i18n::{self, LanguageInfo, Strings};
use crate::key_tools::{CopyIdDialog, KeyGenDialog, KeyMessage};
use crate::preview::{PreviewMessage, PreviewState};
use crate::prompts::{PromptBroker, PromptDialog, PromptMessage, PromptQueue};
use crate::properties::{PropertiesDialog, PropertiesMessage};
use crate::queue_store::{HistoryMessage, HistoryView, QueueStore};
use crate::search::{SearchDialog, SearchMessage, SearchResults};
use crate::secret_text::SecretText;
use crate::session::{Session, TabOrigin, WindowState};
use crate::settings::{Layout, Settings, ThemePreference};
use crate::settings_navigation::{NavigationMessage, NavigationState};
use crate::shortcut_editor::{ShortcutEditor, ShortcutMessage};
use crate::site_actions::PendingAction;
use crate::site_exchange::{ExchangeMessage, ExportDialog, ImportDialog};
use crate::site_form::{SiteField, SiteForm};
use crate::transfer_settings::TransferSetting;
use crate::transfers::{Drag, DropTarget, TransferAction, TransferTarget};
use crate::updates::{CheckState, UpdateMessage, UpdateSource};
use crate::watch::{FolderWatch, WatchDialog, WatchMessage};
use crate::{
    edits, file_list, opener, preview, prompts, queue_store, system_theme, theme, transfers, ui,
    updates, watch,
};

mod connections;
mod dialogs;
mod session;
mod storage;
mod tabs;
#[cfg(test)]
mod tests;

// Types

pub type TabId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadState {
    Loading,
    Ready,
    Failed(Error),
    Disconnected,
}

#[derive(Debug)]
pub struct Tab {
    pub id: TabId,
    pub file_system: Arc<dyn FileSystem>,
    pub path: String,
    pub path_input: String,
    pub entries: Vec<Entry>,
    pub selection: Vec<usize>,
    pub(crate) anchor: Option<usize>,
    pub(crate) cursor: Option<usize>,
    pub state: LoadState,
    pub sort_key: SortKey,
    pub sort_order: SortOrder,
    pub title: Option<String>,
    pub origin: TabOrigin,
    pub(crate) viewport: Option<Viewport>,
    pub list: ListState,
    pub search: Option<SearchResults>,
    start_path: Option<String>,
    request: u64,
    relist_pending: bool,
}

#[derive(Debug, Default)]
pub struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Browser,
    Connect,
    Sites,
    Settings,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteSelection {
    Site(String),
    Folder(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterMode {
    Unlock,
    Create,
    Change,
}

// The file dialogs keep the folder they were opened in: the tab may show another one by the
// time they are confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Dialog {
    NewFolder {
        tab: TabId,
        directory: String,
        name: String,
    },
    Rename {
        tab: TabId,
        directory: String,
        original: String,
        name: String,
    },
    Delete {
        tab: TabId,
        directory: String,
        names: Vec<String>,
        is_directory: bool,
    },
    Conflict {
        conflict: Conflict,
        apply_to_all: bool,
    },
    HostKey {
        fingerprint: String,
        certificate: bool,
        host: String,
        jump: bool,
        relay: bool,
        address: HostAddress,
        upload: Option<Box<CopyIdDialog>>,
    },
    NewSiteFolder {
        parent: String,
        name: String,
    },
    DeleteSite {
        id: String,
        name: String,
    },
    DeleteSiteFolder {
        folder: String,
        sites: usize,
    },
    MasterPassword {
        mode: MasterMode,
        password: SecretText,
        confirm: SecretText,
        error: Option<Error>,
        busy: bool,
    },
    Sync(Box<SyncDialog>),
    Update {
        version: String,
        url: String,
    },
    ExportSites(Box<ExportDialog>),
    ImportSites(Box<ImportDialog>),
    Search(Box<SearchDialog>),
    Properties(Box<PropertiesDialog>),
    Bookmarks(Box<BookmarksDialog>),
    Prompt(Box<PromptDialog>),
    FolderChooser(Box<FolderChooser>),
    KeyGen(Box<KeyGenDialog>),
    CopyId(Box<CopyIdDialog>),
    Watch(Box<WatchDialog>),
    BatchRename(Box<BatchRenameDialog>),
    // Asks before closing drops edited files that are not uploaded yet; the dialog it covered
    // comes back when the question is cancelled.
    PendingEdits {
        closing: Closing,
        waiting: bool,
        previous: Option<Box<Dialog>>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuId {
    Bookmarks(TabId),
    Context(ContextTarget),
    PaneActions(TabId),
    Sites,
    TopBar,
    Transfers,
}

#[derive(Debug, Clone)]
pub enum MenuMessage {
    Toggle(MenuId),
    Close,
    Choose(Box<Message>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowChange {
    Moved(Point),
    Resized(Size),
}

#[derive(Debug, Clone)]
pub enum Message {
    Menu(MenuMessage),
    ContextMenu(ContextMessage),
    SystemThemeChanged(Mode),
    ShowPage(Page),
    ThemeSelected(ThemePreference),
    Accent(AccentMessage),
    LanguageSelected(Option<String>),
    LayoutSelected(Layout),
    NewTab(usize),
    SelectTab(TabId),
    CloseTab(TabId),
    Tab(TabId, TabMessage),
    HomeResolved(TabId, Result<String, Error>),
    Listed(TabId, u64, String, Result<Vec<Entry>, Error>),
    ConnectField(Field),
    ConnectSubmitted,
    Connected(Result<Arc<dyn FileSystem>, Error>),
    HostKeyAnswered(Option<bool>),
    DialogInput(String),
    DialogConfirmed,
    DialogCancelled,
    OperationFinished(TabId, Result<(), Error>),
    SiteSelected(SiteSelection),
    SiteNew,
    SiteFolderNew,
    SiteDuplicate,
    SiteDelete,
    SiteField(SiteField),
    SiteSave {
        connect: bool,
    },
    SiteEditCancelled,
    SiteChooseLocalPath,
    SiteConnect(String),
    SecretsLoaded(String, Result<Vec<(String, Option<SecretText>)>, Error>),
    SecretStored(String, Result<(), Error>),
    SecretDeleted(Result<(), Error>),
    ConnectSaveAsSite,
    SecretBackendSelected(SecretBackend),
    ChangeMasterPassword,
    MasterPasswordInput(SecretText),
    MasterConfirmInput(SecretText),
    VaultUnlocked(Result<Vault, Error>),
    VaultCreated(Result<Moved<Vault>, Error>),
    VaultChanged(Result<Vault, Error>),
    KeyringRestored(Result<Moved<()>, Error>),
    TransferEvent(TransferEvent),
    Transfer(TransferAction),
    TransferTo {
        from: TabId,
        to: TabId,
    },
    ConflictAnswered(ConflictDecision),
    ConflictApplyToAll(bool),
    TransferSetting(TransferSetting),
    SettingsSubmitted,
    ModifiersChanged(Modifiers),
    DragEntered(DropTarget),
    DragLeft(DropTarget, Option<DropTarget>),
    CursorMoved(Point),
    MouseReleased,
    KeyPressed {
        key: Key,
        modifiers: Modifiers,
        captured: bool,
    },
    RunAction(Action),
    Compare(CompareMessage),
    PaletteQuery(String),
    PaletteMove(isize),
    PaletteSubmitted,
    PaletteClosed,
    Reconnect(TabId),
    Window(window::Id, window::Event),
    WindowClosing(window::Id, bool),
    WindowSettled(WindowChange, bool),
    Edit(EditMessage),
    Update(UpdateMessage),
    RecentSelected(usize),
    RecentRemoved(usize),
    RecentCleared,
    RememberRecent(bool),
    SiteExchange(ExchangeMessage),
    History(HistoryMessage),
    HistoryScrolled(Viewport),
    List(ListMessage),
    Search(SearchMessage),
    Properties(PropertiesMessage),
    Preview(PreviewMessage),
    Prompt(PromptMessage),
    FolderChooser(ChooserMessage),
    SettingsNavigation(NavigationMessage),
    Shortcut(ShortcutMessage),
    Key(KeyMessage),
    Watch(WatchMessage),
    BatchRename(BatchRenameMessage),
}

#[derive(Debug, Clone)]
pub enum TabMessage {
    Select(usize),
    Open(usize),
    Up,
    Refresh,
    PathEdited(String),
    PathSubmitted,
    SortBy(SortKey),
    NewFolder,
    Rename,
    Delete,
    CopyToOtherPane,
    Scrolled(Viewport),
    Edit,
}

pub struct Hoplix {
    pub settings: Settings,
    pub accent_editor: AccentEditor,
    pub system_mode: Mode,
    pub languages: Vec<LanguageInfo>,
    pub strings: Strings,
    pub panes: Vec<Pane>,
    pub focused_pane: usize,
    pub page: Page,
    pub notice: Option<String>,
    pub secret_notice: Option<String>,
    pub connect_form: ConnectForm,
    pub recent: RecentList,
    pub dialog: Option<Dialog>,
    pub(crate) parked_dialog: Option<Dialog>,
    // Questions that arrive while another dialog is open wait here instead of replacing it.
    pub(crate) waiting_dialogs: VecDeque<Dialog>,
    pub sites: SiteList,
    pub(crate) known_sites: KnownSites,
    pub(crate) unreadable_files: HashSet<&'static str>,
    pub(crate) settings_unsaved: bool,
    pub(crate) settings_save_failed: bool,
    pub site_selection: Option<SiteSelection>,
    pub site_form: Option<SiteForm>,
    pub secret_backend: SecretBackend,
    pub vault: Option<Vault>,
    pub(crate) pending: Option<PendingAction>,
    pub(crate) config_dir: Option<PathBuf>,
    pub transfers: TransferQueue,
    pub transfer_jobs: Vec<JobSnapshot>,
    pub transfer_panel_open: bool,
    pub transfer_targets: HashMap<JobId, TransferTarget>,
    pub(crate) conflicts: VecDeque<Conflict>,
    pub(crate) store: QueueStore,
    pub history: HistoryView,
    pub(crate) history_viewport: Option<Viewport>,
    pub(crate) modifiers: Modifiers,
    pub drag: Option<Drag>,
    pub drop_target: Option<DropTarget>,
    pub palette: Option<Palette>,
    pub menu: Option<MenuId>,
    pub context: ContextState,
    pub compare: CompareState,
    pub watch: Option<FolderWatch>,
    pub(crate) window: WindowState,
    // The size and position to restore, kept while the window is maximised or minimised.
    pub(crate) normal_window: WindowState,
    window_id: Option<window::Id>,
    pub(crate) reconnect: Option<(TabId, String)>,
    pub(crate) trusted: Vec<HostKeyTrust>,
    pub(crate) services: Services,
    pub edits: Edits,
    pub update_state: CheckState,
    pub bookmarks: Bookmarks,
    pub(crate) search_handles: HashMap<TabId, iced::task::Handle>,
    pub(crate) search_generation: u64,
    pub(crate) properties_task: Option<iced::task::Handle>,
    pub(crate) properties_generation: u64,
    pub(crate) update_task: Option<iced::task::Handle>,
    pub preview: PreviewState,
    pub settings_navigation: NavigationState,
    pub shortcut_editor: ShortcutEditor,
    pub pointer: Option<DropTarget>,
    pub file_drop: Option<FileDrop>,
    pub prompts: PromptQueue,
    next_tab_id: TabId,
}

pub(crate) type Connector = Arc<
    dyn Fn(
            ConnectionParams,
            Route,
            ConnectionOptions,
            TrustStore,
            Vec<HostKeyTrust>,
        ) -> BoxFuture<'static, Result<Arc<dyn FileSystem>, Error>>
        + Send
        + Sync,
>;

#[derive(Clone)]
pub(crate) struct Services {
    pub keyring: Keyring,
    pub connector: Connector,
    pub local: Arc<dyn FileSystem>,
    pub opener: Opener,
    pub temp_dir: PathBuf,
    pub update_source: UpdateSource,
    pub update_delay: Duration,
    pub preview_delay: Duration,
    pub watch_settle: Duration,
    pub prompts: PromptBroker,
    pub portable: bool,
}

impl Default for Services {
    fn default() -> Self {
        let prompts = PromptBroker::default();
        let prompter: SharedPrompter = Arc::new(prompts.clone());
        Self {
            keyring: Keyring::default(),
            connector: Arc::new(move |params, route, options, trust_store, trusted| {
                let prompter = Arc::clone(&prompter);
                Box::pin(async move {
                    hoplix_core::connect_via_prompting(
                        &params,
                        &route,
                        &options,
                        &trust_store,
                        &trusted,
                        Some(prompter),
                    )
                    .await
                })
            }),
            local: Arc::new(LocalFileSystem),
            opener: Arc::new(opener::open),
            temp_dir: std::env::temp_dir(),
            update_source: updates::github_source(),
            update_delay: updates::STARTUP_DELAY,
            preview_delay: preview::DEBOUNCE,
            watch_settle: hoplix_core::DEFAULT_SETTLE,
            prompts,
            portable: false,
        }
    }
}

// Panes

impl Pane {
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
}

impl Tab {
    pub(crate) fn new(
        id: TabId,
        file_system: Arc<dyn FileSystem>,
        origin: TabOrigin,
        state: LoadState,
    ) -> Self {
        Self {
            id,
            file_system,
            path: String::new(),
            path_input: String::new(),
            entries: Vec::new(),
            selection: Vec::new(),
            anchor: None,
            cursor: None,
            state,
            sort_key: SortKey::default(),
            sort_order: SortOrder::default(),
            title: None,
            origin,
            viewport: None,
            list: ListState::default(),
            search: None,
            start_path: None,
            request: 0,
            relist_pending: false,
        }
    }

    pub(crate) fn is_local(&self) -> bool {
        self.title.is_none() && !self.file_system.is_remote()
    }

    pub(crate) fn is_ready(&self) -> bool {
        !self.path.is_empty() && self.state == LoadState::Ready
    }

    pub(crate) fn endpoint(&self) -> SyncEndpoint {
        SyncEndpoint::new(Arc::clone(&self.file_system), self.path.clone())
    }

    pub(crate) fn is_open(&self) -> bool {
        !self.path.is_empty() && self.state != LoadState::Disconnected
    }

    // While another folder loads, the rows of the previous one stay visible and selectable, but
    // the tab is about to change its path.
    pub(crate) fn is_listed(&self) -> bool {
        self.is_open() && self.state != LoadState::Loading
    }

    pub(crate) fn shows_folder(&self, path: &str) -> bool {
        let shown = if self.path.is_empty() {
            self.start_path.as_deref().unwrap_or_default()
        } else {
            &self.path
        };
        same_folder(shown, path)
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        match self.selection.as_slice() {
            [index] => self.entries.get(*index),
            _ => None,
        }
    }

    pub fn selected_entries(&self) -> Vec<&Entry> {
        self.selection
            .iter()
            .filter_map(|index| self.entries.get(*index))
            .collect()
    }

    pub fn transfer_sources(&self) -> Vec<String> {
        if let Some(results) = &self.search {
            return results
                .selected
                .and_then(|index| results.hits.get(index))
                .map(|hit| vec![hit.path.clone()])
                .unwrap_or_default();
        }
        self.selected_entries()
            .iter()
            .map(|entry| self.file_system.join(&self.path, &entry.name))
            .collect()
    }

    pub fn has_transfer_sources(&self) -> bool {
        match &self.search {
            Some(results) => results
                .selected
                .is_some_and(|index| index < results.hits.len()),
            None => self
                .selection
                .iter()
                .any(|index| *index < self.entries.len()),
        }
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.selection.contains(&index)
    }

    pub(crate) fn clear_selection(&mut self) {
        self.selection.clear();
        self.anchor = None;
        self.cursor = None;
    }
}

impl Dialog {
    pub fn can_confirm(&self) -> bool {
        match self {
            Self::NewFolder { name, .. } => is_valid_name(name),
            Self::Rename { original, name, .. } => is_valid_name(name) && name.trim() != original,
            Self::NewSiteFolder { name, .. } => is_valid_name(name),
            Self::MasterPassword {
                mode,
                password,
                confirm,
                busy,
                ..
            } => {
                !busy
                    && !password.is_empty()
                    && (*mode == MasterMode::Unlock || password == confirm)
            }
            Self::Sync(dialog) => dialog.can_start(),
            Self::ExportSites(dialog) => dialog.can_confirm(),
            Self::ImportSites(dialog) => dialog.can_confirm(),
            Self::Search(dialog) => dialog.can_start(),
            Self::Properties(dialog) => dialog.can_confirm(),
            Self::FolderChooser(dialog) => dialog.can_confirm(),
            Self::KeyGen(dialog) => dialog.can_confirm(),
            Self::CopyId(dialog) => dialog.can_confirm(),
            Self::Watch(dialog) => dialog.can_start(),
            Self::BatchRename(dialog) => dialog.can_confirm(),
            Self::PendingEdits { waiting, .. } => !waiting,
            Self::Bookmarks(_) | Self::Prompt(_) => true,
            Self::Delete { .. }
            | Self::Conflict { .. }
            | Self::HostKey { .. }
            | Self::DeleteSite { .. }
            | Self::DeleteSiteFolder { .. }
            | Self::Update { .. } => true,
        }
    }
}

// Application

impl Hoplix {
    pub fn new() -> (Self, Task<Message>) {
        let services = Services {
            portable: hoplix_core::is_portable(),
            ..Services::default()
        };
        edits::remove_stale_folders_in_background(services.temp_dir.clone());
        Self::load(config_dir(), services)
    }

    pub(crate) fn load(config_dir: Option<PathBuf>, services: Services) -> (Self, Task<Message>) {
        let read = Settings::read(config_dir.as_deref());
        let settings = read.as_ref().map(Settings::clone).unwrap_or_default();
        let languages = i18n::available_languages();
        let strings = i18n::load(&i18n::resolve(settings.language.as_deref(), &languages));
        let mut app = Self::with_settings(settings, config_dir);
        app.services = services;
        app.secret_backend = app.default_secret_backend();
        app.apply_transfer_settings();
        app.languages = languages;
        app.strings = strings;
        if let Err(error) = read {
            app.loaded::<()>(crate::settings::FILE_NAME, Err(error));
        }
        if let Some(directory) = app.config_dir.clone() {
            let sites = SiteList::load(&directory);
            app.sites = app.loaded(SITES_FILE, sites);
            app.known_sites = app.sites.known();
            if !app.sites.retired.is_empty() && app.notice.is_none() {
                app.notice = Some(app.strings.format(
                    "storage.retired_sites",
                    &[("count", &app.sites.retired.len().to_string())],
                ));
            }
        }
        app.load_recent();
        app.load_history();
        app.restore_queue();
        if let Some(directory) = app.config_dir.clone() {
            let bookmarks = Bookmarks::load(&directory);
            app.bookmarks = app.loaded(BOOKMARKS_FILE, bookmarks);
        }
        let session = app
            .config_dir
            .as_deref()
            .map(Session::load)
            .unwrap_or_default();
        let mut tasks = vec![read_system_theme()];
        tasks.push(app.restore_session(&session));
        tasks.push(app.start_update_check());
        app.offer_update();
        (app, Task::batch(tasks))
    }

    pub(crate) fn with_settings(settings: Settings, config_dir: Option<PathBuf>) -> Self {
        let secret_backend = config_dir
            .as_deref()
            .map(SecretBackend::detect)
            .unwrap_or_default();
        Self {
            accent_editor: AccentEditor::new(settings.accent),
            system_mode: theme::mode_override().unwrap_or_default(),
            languages: Vec::new(),
            strings: Strings::default(),
            panes: Vec::new(),
            focused_pane: 0,
            page: Page::Browser,
            notice: None,
            secret_notice: None,
            connect_form: ConnectForm::default(),
            recent: RecentList::default(),
            dialog: None,
            parked_dialog: None,
            waiting_dialogs: VecDeque::new(),
            sites: SiteList::default(),
            known_sites: KnownSites::default(),
            unreadable_files: HashSet::new(),
            settings_unsaved: false,
            settings_save_failed: false,
            site_selection: None,
            site_form: None,
            secret_backend,
            vault: None,
            pending: None,
            config_dir,
            transfers: TransferQueue::default(),
            transfer_jobs: Vec::new(),
            transfer_panel_open: false,
            transfer_targets: HashMap::new(),
            conflicts: VecDeque::new(),
            store: QueueStore::default(),
            history: HistoryView::default(),
            history_viewport: None,
            modifiers: Modifiers::default(),
            drag: None,
            drop_target: None,
            palette: None,
            menu: None,
            context: ContextState::default(),
            compare: CompareState::default(),
            watch: None,
            window: WindowState::default(),
            normal_window: WindowState::default(),
            window_id: None,
            reconnect: None,
            trusted: Vec::new(),
            next_tab_id: 1,
            services: Services::default(),
            edits: Edits::default(),
            update_state: CheckState::default(),
            bookmarks: Bookmarks::default(),
            search_handles: HashMap::new(),
            search_generation: 0,
            properties_task: None,
            properties_generation: 0,
            update_task: None,
            preview: PreviewState::default(),
            settings_navigation: NavigationState::default(),
            shortcut_editor: ShortcutEditor::default(),
            pointer: None,
            file_drop: None,
            prompts: PromptQueue::default(),
            settings,
        }
    }

    pub fn title(&self) -> String {
        let name = self.strings.get("app.name");
        match self.focused_tab() {
            Some(tab) if !tab.path.is_empty() => {
                format!("{} – {name}", ui::tab_title(tab))
            }
            _ => name.to_string(),
        }
    }

    pub fn theme(&self) -> Theme {
        let mode = match self.settings.theme {
            ThemePreference::System => theme::mode_override().unwrap_or(self.system_mode),
            ThemePreference::Light => Mode::Light,
            ThemePreference::Dark => Mode::Dark,
        };
        theme::app_theme(mode, self.settings.accent)
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let theme_changes = if theme::mode_override().is_some() {
            Subscription::none()
        } else {
            system_theme::changes().map(Message::SystemThemeChanged)
        };
        Subscription::batch([
            theme_changes,
            transfers::subscription(self),
            edits::subscription(self),
            queue_store::subscription(self),
            file_list::subscription(),
            preview::subscription(self),
            prompts::subscription(self),
            watch::subscription(self),
        ])
    }

    pub fn view(&self) -> Element<'_, Message> {
        ui::view(self)
    }

    // Update

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let active = self.active_tabs();
        let page = self.page;
        let notice = self.notice.clone();
        let overlay_was_open = self.has_overlay();
        let dialog_was_open = self.dialog.is_some();
        let task = self.handle(message);
        if page == Page::Settings && self.page != page {
            self.save_pending_settings();
        }
        if self.page != page && self.notice == notice {
            self.notice = None;
        }
        self.check_watch();
        let task = match self.follow_active_tabs(&active) {
            Some(follow) => Task::batch([task, follow]),
            None => task,
        };
        let task = if self.dialog.is_none() && self.has_waiting_prompts() {
            Task::batch([task, self.show_next_prompt()])
        } else {
            task
        };
        if self.dialog.is_none() {
            self.dialog = self.waiting_dialogs.pop_front();
        }
        self.show_next_conflict();
        if !dialog_was_open && self.dialog.is_some() {
            // Menus are drawn above dialogs and would still replace one that appeared on its
            // own, and the palette behind it would keep the keys meant for it.
            self.menu = None;
            self.palette = None;
        }
        let task = match self.sync_preview() {
            Some(preview) => Task::batch([task, preview]),
            None => task,
        };
        if !overlay_was_open && self.has_overlay() {
            // The main window keeps its widget state behind an overlay, including a focused
            // field, which would otherwise keep receiving the keys meant for the overlay.
            // Unfocusing first lets an overlay that focuses its own field still do so.
            return operate(focusable::unfocus()).chain(task);
        }
        task
    }

    pub(crate) fn has_overlay(&self) -> bool {
        self.dialog.is_some() || self.palette.is_some()
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::SystemThemeChanged(mode) => {
                self.system_mode = mode;
                return self.apply_title_bar();
            }
            Message::Menu(MenuMessage::Toggle(menu)) => {
                self.menu = (self.menu != Some(menu)).then_some(menu);
            }
            Message::Menu(MenuMessage::Close) => self.menu = None,
            Message::ContextMenu(message) => return self.update_context(message),
            Message::Menu(MenuMessage::Choose(message)) => {
                self.menu = None;
                return self.update(*message);
            }
            Message::ShowPage(page) => {
                self.menu = None;
                self.page = page;
            }
            Message::ThemeSelected(theme) => {
                self.settings.theme = theme;
                self.save_settings();
                return self.apply_title_bar();
            }
            Message::Accent(message) => return self.update_accent(message),
            Message::LanguageSelected(language) => {
                self.settings.language = language;
                self.strings = i18n::load(&i18n::resolve(
                    self.settings.language.as_deref(),
                    &self.languages,
                ));
                self.save_settings();
            }
            Message::LayoutSelected(layout) => {
                self.settings.layout = layout;
                self.save_settings();
                return self.apply_layout();
            }
            Message::NewTab(pane) => return self.open_local_tab(pane, None),
            Message::SelectTab(id) => {
                self.activate_tab(id);
            }
            Message::CloseTab(id) => return self.request_close(Closing::Tab(id)),
            Message::Tab(id, message) => return self.update_tab(id, message),
            Message::HomeResolved(id, result) => return self.resolve_home(id, result),
            Message::Listed(id, request, path, result) => {
                let revealed = self.finish_listing(id, request, path, result);
                if self.tab_by_id(id).is_some_and(|tab| tab.search.is_none()) {
                    self.stop_search(id);
                }
                // A comparison waits for the pending listing instead of restarting twice.
                let listed = if self.take_pending_relist(id, request) {
                    self.refresh(id)
                } else {
                    self.tab_listed(id)
                };
                return match revealed {
                    Some(position) => Task::batch([listed, Self::scroll_to_revealed(id, position)]),
                    None => listed,
                };
            }
            Message::Compare(message) => return self.update_compare(message),
            Message::Watch(message) => return self.update_watch(message),
            Message::BatchRename(message) => return self.update_batch_rename(message),
            // The running connection reads the form when it finishes, so it stays as it was.
            Message::ConnectField(field)
                if !self.connect_form.connecting || matches!(field, Field::ToggleAdvanced) =>
            {
                self.connect_form.edit(field);
            }
            Message::ConnectField(_) => {}
            Message::ConnectSubmitted => return self.connect(None),
            Message::Connected(result) => return self.finish_connect(result),
            Message::HostKeyAnswered(answer) => return self.answer_host_key(answer),
            Message::DialogInput(value) => {
                if let Some(
                    Dialog::NewFolder { name, .. }
                    | Dialog::Rename { name, .. }
                    | Dialog::NewSiteFolder { name, .. },
                ) = &mut self.dialog
                {
                    *name = value;
                }
            }
            Message::MasterPasswordInput(value) => {
                if let Some(Dialog::MasterPassword {
                    password, error, ..
                }) = &mut self.dialog
                {
                    *password = value;
                    *error = None;
                }
            }
            Message::MasterConfirmInput(value) => {
                if let Some(Dialog::MasterPassword { confirm, error, .. }) = &mut self.dialog {
                    *confirm = value;
                    *error = None;
                }
            }
            Message::DialogConfirmed => return self.confirm_dialog(),
            Message::DialogCancelled => {
                if matches!(self.dialog, Some(Dialog::HostKey { .. })) {
                    return self.answer_host_key(None);
                }
                if matches!(self.dialog, Some(Dialog::Prompt(_))) {
                    return self.answer_prompt(false);
                }
                if let Some(Dialog::Conflict { conflict, .. }) = &self.dialog {
                    let job = conflict.job;
                    self.transfers.cancel(job);
                    self.forget_conflict(job);
                    self.dialog = None;
                    self.show_next_conflict();
                    return Task::none();
                }
                if self.dismiss_pending_edits() {
                    return Task::none();
                }
                if matches!(self.dialog, Some(Dialog::MasterPassword { .. })) {
                    self.pending = None;
                }
                if matches!(self.dialog, Some(Dialog::Properties(_))) {
                    self.stop_properties_task();
                }
                if self.stop_batch_rename() {
                    return Task::none();
                }
                self.dialog = None;
                if self.parked_dialog.is_some() {
                    self.return_from_key_folder(None);
                }
            }
            Message::OperationFinished(id, result) => {
                // A failed operation may still have changed the folder, for example when the
                // second of several deleted entries fails, so the listing is refreshed and the
                // error moves to the notice.
                if let Err(error) = result
                    && self.tab_mut(id).is_some()
                {
                    self.notice = Some(ui::error_text(&self.strings, &error));
                }
                return self.refresh(id);
            }
            Message::KeyPressed {
                key,
                modifiers,
                captured,
            } => return self.handle_key(&key, modifiers, captured),
            Message::RunAction(action) => {
                self.palette = None;
                return self.run_action(action);
            }
            message @ (Message::PaletteQuery(_)
            | Message::PaletteMove(_)
            | Message::PaletteSubmitted
            | Message::PaletteClosed) => return self.update_palette(message),
            Message::Reconnect(id) => return self.reconnect_tab(id),
            Message::Window(id, event) => return self.track_window(id, event),
            Message::WindowSettled(change, normal) => self.settle_window(change, normal),
            Message::WindowClosing(id, maximized) => {
                self.window.maximized = maximized;
                return self.request_close(Closing::Window(id));
            }
            message @ (Message::TransferEvent(_)
            | Message::Transfer(_)
            | Message::TransferTo { .. }
            | Message::ConflictAnswered(_)
            | Message::ConflictApplyToAll(_)
            | Message::ModifiersChanged(_)
            | Message::DragEntered(_)
            | Message::DragLeft(..)
            | Message::CursorMoved(_)
            | Message::MouseReleased) => {
                self.track_pointer(&message);
                return self.update_transfers(message);
            }
            Message::Edit(message) => return self.update_edits(message),
            Message::SiteExchange(message) => return self.update_exchange(message),
            Message::History(message) => return self.update_history(message),
            Message::HistoryScrolled(viewport) => self.history_viewport = Some(viewport),
            message @ (Message::RecentSelected(_)
            | Message::RecentRemoved(_)
            | Message::RecentCleared
            | Message::RememberRecent(_)) => return self.update_recent(message),
            Message::Update(message) => return self.update_updates(message),
            Message::List(message) => return self.update_list(message),
            Message::Search(message) => return self.update_search(message),
            Message::Properties(message) => return self.update_properties(message),
            Message::Preview(message) => return self.update_preview(message),
            Message::Shortcut(message) => return self.update_shortcuts(message),
            Message::Prompt(message) => return self.update_prompt(message),
            Message::FolderChooser(message) => return self.update_folder_chooser(message),
            Message::Key(message) => return self.update_keys(message),
            Message::SettingsNavigation(message) => {
                return self.update_settings_navigation(message);
            }
            Message::TransferSetting(setting) => self.update_transfer_setting(setting),
            Message::SettingsSubmitted => self.save_pending_settings(),
            message => return self.update_sites(message),
        }
        Task::none()
    }

    fn update_tab(&mut self, id: TabId, message: TabMessage) -> Task<Message> {
        if let TabMessage::Scrolled(viewport) = message {
            if let Some(tab) = self.tab_mut(id) {
                tab.viewport = Some(viewport);
            }
            return Task::none();
        }
        if let Some((pane, _)) = self.locate(id) {
            self.focused_pane = pane;
        }
        let modifiers = self.modifiers;
        let visible = matches!(message, TabMessage::Select(_))
            .then(|| self.tab_by_id(id).and_then(|tab| self.visible_indices(tab)))
            .flatten();
        let Some(tab) = self.tab_mut(id) else {
            return Task::none();
        };
        match message {
            TabMessage::Select(index) => {
                tab.cursor = Some(index);
                let collapse = transfers::select(tab, index, modifiers);
                if let Some(visible) = &visible {
                    tab.selection
                        .retain(|item| visible.binary_search(item).is_ok());
                }
                self.drag = Some(Drag::new(id, collapse));
            }
            TabMessage::Scrolled(_) => {}
            TabMessage::CopyToOtherPane => {
                if let Some(target) = self.other_pane_tab(id) {
                    return self.start_transfers(id, target);
                }
            }
            TabMessage::Open(index) => {
                let Some(entry) = tab.entries.get(index) else {
                    return Task::none();
                };
                if !entry.is_directory() {
                    return self.open_file(id, index, false);
                }
                let path = tab.file_system.join(&tab.path, &entry.name);
                return self.navigate(id, path);
            }
            TabMessage::Up => {
                if let Some(parent) = tab.file_system.parent(&tab.path) {
                    return self.navigate(id, parent);
                }
            }
            TabMessage::Refresh => return self.refresh(id),
            TabMessage::PathEdited(path) => tab.path_input = path,
            TabMessage::PathSubmitted => {
                let path = crate::format::clean_path(&tab.path_input).to_string();
                if !path.is_empty() {
                    return self.navigate(id, path);
                }
            }
            TabMessage::SortBy(key) => {
                tab.sort_order = if tab.sort_key == key {
                    tab.sort_order.reversed()
                } else {
                    SortOrder::Ascending
                };
                tab.sort_key = key;
                tab.clear_selection();
                sort_entries(&mut tab.entries, tab.sort_key, tab.sort_order);
            }
            TabMessage::NewFolder | TabMessage::Rename | TabMessage::Edit | TabMessage::Delete
                if !tab.is_listed() => {}
            TabMessage::NewFolder => {
                self.dialog = Some(Dialog::NewFolder {
                    tab: id,
                    directory: tab.path.clone(),
                    name: String::new(),
                });
                return ui::focus_input();
            }
            TabMessage::Rename => {
                if let Some(entry) = tab.selected_entry() {
                    self.dialog = Some(Dialog::Rename {
                        tab: id,
                        directory: tab.path.clone(),
                        original: entry.name.clone(),
                        name: entry.name.clone(),
                    });
                    return ui::focus_input();
                }
            }
            TabMessage::Edit => {
                if let [index] = tab.selection[..] {
                    return self.open_file(id, index, true);
                }
            }
            TabMessage::Delete => {
                let entries = tab.selected_entries();
                if !entries.is_empty() {
                    self.dialog = Some(Dialog::Delete {
                        tab: id,
                        directory: tab.path.clone(),
                        names: entries.iter().map(|entry| entry.name.clone()).collect(),
                        is_directory: entries.iter().any(|entry| entry.is_directory()),
                    });
                }
            }
        }
        Task::none()
    }

    // Layout

    fn apply_layout(&mut self) -> Task<Message> {
        let wanted = self.settings.layout.pane_count();
        let mut tasks = Vec::new();
        while self.panes.len() > wanted {
            if let Some(removed) = self.panes.pop() {
                let first = &mut self.panes[0];
                first.tabs.extend(removed.tabs);
            }
        }
        while self.panes.len() < wanted {
            self.panes.push(Pane::default());
            tasks.push(self.open_local_tab(self.panes.len() - 1, None));
        }
        self.focused_pane = self.focused_pane.min(self.panes.len() - 1);
        Task::batch(tasks)
    }

    // Lookup

    pub fn focused_tab(&self) -> Option<&Tab> {
        self.panes.get(self.focused_pane).and_then(Pane::active_tab)
    }

    pub(crate) fn locate(&self, id: TabId) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(pane, target)| {
            target
                .tabs
                .iter()
                .position(|tab| tab.id == id)
                .map(|index| (pane, index))
        })
    }

    pub(crate) fn tab_by_id(&self, id: TabId) -> Option<&Tab> {
        self.panes
            .iter()
            .flat_map(|pane| pane.tabs.iter())
            .find(|tab| tab.id == id)
    }

    pub(crate) fn activate_tab(&mut self, id: TabId) {
        if let Some((pane, index)) = self.locate(id) {
            self.panes[pane].active = index;
            self.focused_pane = pane;
        }
    }

    pub(crate) fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.panes
            .iter_mut()
            .flat_map(|pane| pane.tabs.iter_mut())
            .find(|tab| tab.id == id)
    }

    // Settings

    pub(crate) fn save_settings(&mut self) {
        self.settings_unsaved = false;
        if self.refuse_unreadable(crate::settings::FILE_NAME) {
            return;
        }
        let Some(directory) = &self.config_dir else {
            return;
        };
        match self.settings.save(directory) {
            Ok(()) if self.settings_save_failed => {
                self.settings_save_failed = false;
                self.notice = None;
            }
            Ok(()) => {}
            Err(error) => {
                self.settings_save_failed = true;
                self.notice = Some(
                    self.strings
                        .format("settings.save_failed", &[("detail", &error.to_string())]),
                );
            }
        }
    }

    pub(crate) fn save_pending_settings(&mut self) {
        if self.settings_unsaved {
            self.save_settings();
        }
    }
}

// Operations

#[derive(Debug, Clone, PartialEq, Eq)]
enum Operation {
    CreateDirectory(String),
    Rename(String, String),
    Delete(Vec<String>),
}

impl Operation {
    async fn run(self, file_system: &dyn FileSystem, directory: &str) -> Result<(), Error> {
        match self {
            Self::CreateDirectory(name) => {
                let path = file_system.join(directory, name.trim());
                file_system.create_directory(&path).await
            }
            Self::Rename(from, to) => {
                let source = file_system.join(directory, &from);
                let target = file_system.join(directory, to.trim());
                file_system.rename(&source, &target).await
            }
            Self::Delete(names) => {
                for name in names {
                    let path = file_system.join(directory, &name);
                    remove_recursive(file_system, &path).await?;
                }
                Ok(())
            }
        }
    }
}

// Helpers

pub(crate) fn pending_trust(
    error: &Error,
    trusted: &[HostKeyTrust],
    form: &ConnectForm,
) -> Option<HostKeyTrust> {
    let repeated = trusted.iter().any(|trust| trust.answers(error));
    HostKeyTrust::for_error(error, false)
        .filter(|_| !repeated && trusted.len() <= usize::from(form.uses_jump()))
}

pub(crate) fn host_key_dialog(
    error: &Error,
    pending: HostKeyTrust,
    form: &ConnectForm,
    upload: Option<Box<CopyIdDialog>>,
) -> Dialog {
    Dialog::HostKey {
        fingerprint: pending.fingerprint,
        certificate: error.kind() == ErrorKind::UntrustedCertificate,
        host: error
            .hop()
            .map_or_else(|| form.host.trim().to_string(), str::to_string),
        jump: error.hop().is_some(),
        relay: error.hop().is_some() && form.uses_jump() && form.jump.relay,
        address: pending.address,
        upload,
    }
}

pub(crate) fn same_folder(a: &str, b: &str) -> bool {
    let trim = |path: &str| {
        let trimmed = path.trim().trim_end_matches(['/', '\\']);
        if trimmed.is_empty() || trimmed.ends_with(':') {
            path.trim().to_string()
        } else {
            trimmed.to_string()
        }
    };
    let (a, b) = (trim(a), trim(b));
    !a.is_empty()
        && if cfg!(windows) {
            a.eq_ignore_ascii_case(&b)
        } else {
            a == b
        }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || std::path::Path::new(path).is_absolute()
}

// Tasks

fn read_system_theme() -> Task<Message> {
    if theme::mode_override().is_some() {
        Task::none()
    } else {
        system_theme::current().map(Message::SystemThemeChanged)
    }
}
