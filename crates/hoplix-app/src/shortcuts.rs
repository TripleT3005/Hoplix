use std::collections::BTreeMap;
use std::fmt;

use iced::keyboard::key::Named;
use iced::keyboard::{Key, Modifiers};

use crate::commands::Action;
use crate::i18n::Strings;

// Constants

pub const SETTING_PREFIX: &str = "shortcut.";
pub const MAX_BINDINGS: usize = 2;
const SEPARATOR: char = ',';

const NAMED_KEYS: [(Named, &str, &[&str]); 16] = [
    (Named::Enter, "Enter", &["Return"]),
    (Named::Tab, "Tab", &[]),
    (Named::Space, "Space", &[]),
    (Named::Backspace, "Backspace", &[]),
    (Named::Delete, "Del", &["Delete"]),
    (Named::Insert, "Ins", &["Insert"]),
    (Named::Escape, "Esc", &["Escape"]),
    (Named::Home, "Home", &[]),
    (Named::End, "End", &[]),
    (Named::PageUp, "PageUp", &["PgUp"]),
    (Named::PageDown, "PageDown", &["PgDn"]),
    (Named::ArrowUp, "Up", &["ArrowUp"]),
    (Named::ArrowDown, "Down", &["ArrowDown"]),
    (Named::ArrowLeft, "Left", &["ArrowLeft"]),
    (Named::ArrowRight, "Right", &["ArrowRight"]),
    (Named::ContextMenu, "Menu", &["ContextMenu", "Apps"]),
];

const FUNCTION_KEYS: [Named; 24] = [
    Named::F1,
    Named::F2,
    Named::F3,
    Named::F4,
    Named::F5,
    Named::F6,
    Named::F7,
    Named::F8,
    Named::F9,
    Named::F10,
    Named::F11,
    Named::F12,
    Named::F13,
    Named::F14,
    Named::F15,
    Named::F16,
    Named::F17,
    Named::F18,
    Named::F19,
    Named::F20,
    Named::F21,
    Named::F22,
    Named::F23,
    Named::F24,
];

const CHARACTER_NAMES: [(char, &str); 2] = [('+', "Plus"), (',', "Comma")];
const TEXT_EDITING_LETTERS: [char; 6] = ['a', 'c', 'v', 'x', 'y', 'z'];

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyCode {
    Character(char),
    Named(Named),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub key: KeyCode,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Context {
    Global,
    FileList,
}

#[derive(Debug)]
pub struct Bindable {
    pub id: &'static str,
    pub label: &'static str,
    pub context: Context,
    pub action: Action,
    pub defaults: &'static [Shortcut],
    pub in_text_fields: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    Reserved,
    NeedsModifier,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    UnknownAction(String),
    InvalidShortcut(String),
    TooMany,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Keymap {
    overrides: BTreeMap<&'static str, Vec<Shortcut>>,
}

// Table

const fn plain(named: Named) -> Shortcut {
    Shortcut {
        key: KeyCode::Named(named),
        ctrl: false,
        shift: false,
        alt: false,
    }
}

const fn ctrl(character: char) -> Shortcut {
    Shortcut {
        key: KeyCode::Character(character),
        ctrl: true,
        shift: false,
        alt: false,
    }
}

const fn ctrl_shift(character: char) -> Shortcut {
    Shortcut {
        shift: true,
        ..ctrl(character)
    }
}

const fn alt(named: Named) -> Shortcut {
    Shortcut {
        alt: true,
        ..plain(named)
    }
}

const fn bindable(
    id: &'static str,
    label: &'static str,
    context: Context,
    action: Action,
    defaults: &'static [Shortcut],
) -> Bindable {
    Bindable {
        id,
        label,
        context,
        action,
        defaults,
        in_text_fields: false,
    }
}

const fn text_bindable(
    id: &'static str,
    label: &'static str,
    action: Action,
    defaults: &'static [Shortcut],
) -> Bindable {
    Bindable {
        id,
        label,
        context: Context::Global,
        action,
        defaults,
        in_text_fields: true,
    }
}

pub static BINDABLES: [Bindable; 35] = [
    text_bindable(
        "app.command_palette",
        "command.palette",
        Action::CommandPalette,
        &[ctrl('k')],
    ),
    bindable(
        "app.connect",
        "command.connect",
        Context::Global,
        Action::Connect,
        &[],
    ),
    bindable(
        "app.sites",
        "command.sites",
        Context::Global,
        Action::Sites,
        &[],
    ),
    bindable(
        "app.settings",
        "command.settings",
        Context::Global,
        Action::Settings,
        &[],
    ),
    bindable(
        "app.toggle_theme",
        "command.toggle_theme",
        Context::Global,
        Action::ToggleTheme,
        &[],
    ),
    bindable(
        "app.toggle_layout",
        "command.toggle_layout",
        Context::Global,
        Action::ToggleLayout,
        &[],
    ),
    bindable(
        "app.toggle_transfers",
        "command.toggle_transfers",
        Context::Global,
        Action::ToggleTransfers,
        &[],
    ),
    bindable(
        "tab.new",
        "command.new_tab",
        Context::Global,
        Action::NewTab,
        &[ctrl('t')],
    ),
    bindable(
        "tab.close",
        "command.close_tab",
        Context::Global,
        Action::CloseTab,
        &[ctrl('w')],
    ),
    bindable(
        "tab.next",
        "command.next_tab",
        Context::Global,
        Action::NextTab,
        &[Shortcut {
            ctrl: true,
            ..plain(Named::Tab)
        }],
    ),
    bindable(
        "tab.previous",
        "command.previous_tab",
        Context::Global,
        Action::PreviousTab,
        &[Shortcut {
            ctrl: true,
            shift: true,
            ..plain(Named::Tab)
        }],
    ),
    bindable(
        "site.edit",
        "command.edit_current_site",
        Context::Global,
        Action::EditCurrentSite,
        &[],
    ),
    text_bindable(
        "folder.filter",
        "command.filter",
        Action::Filter,
        &[ctrl('f')],
    ),
    text_bindable(
        "folder.search",
        "command.search",
        Action::SearchSubfolders,
        &[ctrl_shift('f')],
    ),
    bindable(
        "folder.compare",
        "command.compare",
        Context::Global,
        Action::Compare,
        &[ctrl('d')],
    ),
    bindable(
        "folder.synchronise",
        "command.synchronise",
        Context::Global,
        Action::Synchronise,
        &[ctrl_shift('d')],
    ),
    bindable(
        "folder.watch",
        "command.watch",
        Context::Global,
        Action::WatchFolder,
        &[],
    ),
    bindable(
        "folder.refresh",
        "command.refresh",
        Context::FileList,
        Action::Refresh,
        &[plain(Named::F5)],
    ),
    bindable(
        "folder.up",
        "command.up",
        Context::FileList,
        Action::Up,
        &[alt(Named::ArrowUp), plain(Named::Backspace)],
    ),
    bindable(
        "folder.back",
        "command.back",
        Context::FileList,
        Action::Back,
        &[alt(Named::ArrowLeft)],
    ),
    bindable(
        "folder.forward",
        "command.forward",
        Context::FileList,
        Action::Forward,
        &[alt(Named::ArrowRight)],
    ),
    bindable(
        "folder.new_folder",
        "command.new_folder",
        Context::FileList,
        Action::NewFolder,
        &[],
    ),
    bindable(
        "bookmark.add",
        "command.add_bookmark",
        Context::FileList,
        Action::AddBookmark,
        &[ctrl('b')],
    ),
    bindable(
        "bookmark.edit",
        "command.edit_bookmarks",
        Context::FileList,
        Action::EditBookmarks,
        &[],
    ),
    bindable(
        "file.open",
        "command.open_selection",
        Context::FileList,
        Action::Open,
        &[plain(Named::Enter)],
    ),
    bindable(
        "file.edit",
        "command.edit",
        Context::FileList,
        Action::Edit,
        &[plain(Named::F4)],
    ),
    bindable(
        "file.rename",
        "command.rename",
        Context::FileList,
        Action::Rename,
        &[plain(Named::F2)],
    ),
    bindable(
        "file.rename_multiple",
        "command.batch_rename",
        Context::FileList,
        Action::BatchRename,
        &[Shortcut {
            shift: true,
            ..plain(Named::F2)
        }],
    ),
    bindable(
        "file.delete",
        "command.delete",
        Context::FileList,
        Action::Delete,
        &[plain(Named::Delete)],
    ),
    bindable(
        "file.select_all",
        "command.select_all",
        Context::FileList,
        Action::SelectAll,
        &[ctrl('a')],
    ),
    bindable(
        "file.preview",
        "command.toggle_preview",
        Context::FileList,
        Action::TogglePreview,
        &[plain(Named::F3)],
    ),
    bindable(
        "file.copy_path",
        "command.copy_path",
        Context::FileList,
        Action::CopyPath,
        &[ctrl_shift('c')],
    ),
    bindable(
        "file.properties",
        "command.properties",
        Context::FileList,
        Action::Properties,
        &[alt(Named::Enter)],
    ),
    bindable(
        "file.copy_to_other",
        "command.copy_to_other",
        Context::FileList,
        Action::CopyToOtherSide,
        &[],
    ),
    bindable(
        "file.context_menu",
        "command.context_menu",
        Context::FileList,
        Action::ContextMenu,
        &[
            Shortcut {
                shift: true,
                ..plain(Named::F10)
            },
            plain(Named::ContextMenu),
        ],
    ),
];

pub fn bindable_by_id(id: &str) -> Option<&'static Bindable> {
    BINDABLES.iter().find(|bindable| bindable.id == id)
}

pub fn bindable_for(action: &Action) -> Option<&'static Bindable> {
    BINDABLES.iter().find(|bindable| bindable.action == *action)
}

// Shortcuts

impl Shortcut {
    pub fn from_key(key: &Key, modifiers: Modifiers) -> Option<Self> {
        let code = match key.as_ref() {
            Key::Character(text) => {
                let mut characters = text.chars().flat_map(char::to_lowercase);
                let character = characters.next()?;
                if characters.next().is_some() || character.is_whitespace() {
                    return None;
                }
                KeyCode::Character(character)
            }
            Key::Named(named) if is_supported(named) => KeyCode::Named(named),
            _ => return None,
        };
        Some(Self {
            key: code,
            ctrl: modifiers.command(),
            shift: modifiers.shift(),
            alt: modifiers.alt(),
        })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key = parts.pop().filter(|key| !key.is_empty())?;
        let mut shortcut = Self {
            key: parse_key(key)?,
            ctrl: false,
            shift: false,
            alt: false,
        };
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut shortcut.ctrl,
                "shift" => &mut shortcut.shift,
                "alt" => &mut shortcut.alt,
                _ => return None,
            };
            if *flag {
                return None;
            }
            *flag = true;
        }
        Some(shortcut)
    }

    pub fn display(&self, strings: &Strings) -> String {
        let mut parts: Vec<String> = Vec::with_capacity(4);
        if self.ctrl {
            parts.push(strings.get("shortcut.ctrl").to_string());
        }
        if self.shift {
            parts.push(strings.get("shortcut.shift").to_string());
        }
        if self.alt {
            parts.push(strings.get("shortcut.alt").to_string());
        }
        parts.push(match self.key {
            KeyCode::Character(character) => character.to_uppercase().collect(),
            KeyCode::Named(named) => match named {
                Named::ArrowUp => "↑".to_string(),
                Named::ArrowDown => "↓".to_string(),
                Named::ArrowLeft => "←".to_string(),
                Named::ArrowRight => "→".to_string(),
                named if FUNCTION_KEYS.contains(&named) => key_name(named).to_string(),
                named => strings
                    .get(&format!("shortcut.key.{}", key_name(named).to_lowercase()))
                    .to_string(),
            },
        });
        parts.join("+")
    }

    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt
    }

    pub fn check(&self, bindable: &Bindable) -> Result<(), Rejection> {
        let named = match self.key {
            KeyCode::Named(named) => Some(named),
            KeyCode::Character(_) => None,
        };
        let clipboard = self.ctrl
            && !self.alt
            && matches!(self.key, KeyCode::Character(character) if "cvxyz".contains(character));
        let reserved = matches!(named, Some(Named::Escape))
            || (matches!(named, Some(Named::Tab)) && !self.ctrl)
            || (self.alt && !self.ctrl && matches!(named, Some(Named::F4 | Named::Space)))
            || (self.shift && !self.ctrl && matches!(named, Some(Named::Insert | Named::Delete)))
            || (self.ctrl && !self.alt && matches!(named, Some(Named::Insert)))
            || (!self.has_modifier() && named.is_some_and(is_caret_key))
            || clipboard;
        if reserved {
            return Err(Rejection::Reserved);
        }
        if bindable.in_text_fields && self.breaks_text_input() {
            return Err(Rejection::Reserved);
        }
        if !self.has_modifier() && !named.is_some_and(stands_alone) {
            return Err(Rejection::NeedsModifier);
        }
        Ok(())
    }

    fn breaks_text_input(&self) -> bool {
        match self.key {
            KeyCode::Character(character) => {
                (self.ctrl && self.alt) || (self.ctrl && TEXT_EDITING_LETTERS.contains(&character))
            }
            KeyCode::Named(named) => {
                let editing = matches!(named, Named::Delete | Named::Insert | Named::Backspace);
                is_caret_key(named) || (editing && !self.alt)
            }
        }
    }
}

impl fmt::Display for Shortcut {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.ctrl {
            formatter.write_str("Ctrl+")?;
        }
        if self.shift {
            formatter.write_str("Shift+")?;
        }
        if self.alt {
            formatter.write_str("Alt+")?;
        }
        match self.key {
            KeyCode::Character(character) => match CHARACTER_NAMES
                .iter()
                .find(|(candidate, _)| *candidate == character)
            {
                Some((_, name)) => formatter.write_str(name),
                None => write!(formatter, "{}", character.to_uppercase()),
            },
            KeyCode::Named(named) => formatter.write_str(key_name(named)),
        }
    }
}

fn parse_key(text: &str) -> Option<KeyCode> {
    let lower = text.to_ascii_lowercase();
    if let Some(named) = NAMED_KEYS.iter().find_map(|(named, name, aliases)| {
        (name.eq_ignore_ascii_case(text) || aliases.iter().any(|a| a.eq_ignore_ascii_case(text)))
            .then_some(*named)
    }) {
        return Some(KeyCode::Named(named));
    }
    if let Some(number) = lower
        .strip_prefix('f')
        .and_then(|n| n.parse::<usize>().ok())
    {
        return FUNCTION_KEYS
            .get(number.checked_sub(1)?)
            .map(|named| KeyCode::Named(*named));
    }
    if let Some((character, _)) = CHARACTER_NAMES
        .iter()
        .find(|(_, name)| name.eq_ignore_ascii_case(text))
    {
        return Some(KeyCode::Character(*character));
    }
    let mut characters = text.chars().flat_map(char::to_lowercase);
    let character = characters.next()?;
    (characters.next().is_none()
        && !character.is_whitespace()
        && !character.is_control()
        && character != '+'
        && character != SEPARATOR)
        .then_some(KeyCode::Character(character))
}

fn key_name(named: Named) -> &'static str {
    if let Some(index) = FUNCTION_KEYS.iter().position(|key| *key == named) {
        return FUNCTION_NAMES[index];
    }
    NAMED_KEYS
        .iter()
        .find(|(candidate, _, _)| *candidate == named)
        .map_or("", |(_, name, _)| name)
}

const FUNCTION_NAMES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];

fn is_supported(named: Named) -> bool {
    FUNCTION_KEYS.contains(&named) || NAMED_KEYS.iter().any(|(key, _, _)| *key == named)
}

fn stands_alone(named: Named) -> bool {
    FUNCTION_KEYS.contains(&named)
        || matches!(named, Named::Delete | Named::Insert | Named::ContextMenu)
}

fn is_caret_key(named: Named) -> bool {
    matches!(
        named,
        Named::ArrowUp
            | Named::ArrowDown
            | Named::ArrowLeft
            | Named::ArrowRight
            | Named::Home
            | Named::End
            | Named::PageUp
            | Named::PageDown
    )
}

pub fn parse_list(text: &str) -> Option<Vec<Shortcut>> {
    if text.trim().is_empty() {
        return Some(Vec::new());
    }
    let shortcuts = text
        .split(SEPARATOR)
        .map(Shortcut::parse)
        .collect::<Option<Vec<_>>>()?;
    let mut unique: Vec<Shortcut> = Vec::with_capacity(shortcuts.len());
    for shortcut in shortcuts {
        if !unique.contains(&shortcut) {
            unique.push(shortcut);
        }
    }
    Some(unique)
}

pub fn list_text(shortcuts: &[Shortcut]) -> String {
    shortcuts
        .iter()
        .map(Shortcut::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

// Keymap

impl Keymap {
    pub fn bindings(&self, bindable: &Bindable) -> &[Shortcut] {
        self.overrides
            .get(bindable.id)
            .map_or(bindable.defaults, Vec::as_slice)
    }

    pub fn bindings_for(&self, action: &Action) -> &[Shortcut] {
        bindable_for(action).map_or(&[], |bindable| self.bindings(bindable))
    }

    pub fn owner(&self, shortcut: &Shortcut) -> Option<&'static Bindable> {
        BINDABLES
            .iter()
            .find(|bindable| self.bindings(bindable).contains(shortcut))
    }

    pub fn action_for(&self, shortcut: &Shortcut) -> Option<Action> {
        self.owner(shortcut).map(|bindable| bindable.action.clone())
    }

    pub fn is_customised(&self, bindable: &Bindable) -> bool {
        self.overrides.contains_key(bindable.id)
    }

    pub fn is_empty(&self) -> bool {
        self.overrides.is_empty()
    }

    pub fn set(&mut self, bindable: &'static Bindable, shortcuts: Vec<Shortcut>) {
        if shortcuts == bindable.defaults {
            self.overrides.remove(bindable.id);
        } else {
            self.overrides.insert(bindable.id, shortcuts);
        }
    }

    pub fn assign(&mut self, bindable: &'static Bindable, shortcuts: Vec<Shortcut>) {
        for shortcut in &shortcuts {
            while let Some(other) = self.owner(shortcut).filter(|other| other.id != bindable.id) {
                let remaining: Vec<Shortcut> = self
                    .bindings(other)
                    .iter()
                    .copied()
                    .filter(|candidate| candidate != shortcut)
                    .collect();
                self.set(other, remaining);
            }
        }
        self.set(bindable, shortcuts);
    }

    pub fn reset(&mut self, bindable: &'static Bindable) {
        self.assign(bindable, bindable.defaults.to_vec());
    }

    pub fn reset_all(&mut self) {
        self.overrides.clear();
    }

    pub fn load_entry(&mut self, id: &str, value: &str) -> Result<(), ParseError> {
        let bindable =
            bindable_by_id(id).ok_or_else(|| ParseError::UnknownAction(id.to_string()))?;
        let shortcuts =
            parse_list(value).ok_or_else(|| ParseError::InvalidShortcut(value.to_string()))?;
        if shortcuts.len() > MAX_BINDINGS {
            return Err(ParseError::TooMany);
        }
        self.set(bindable, shortcuts);
        Ok(())
    }

    pub fn entries(&self) -> Vec<(String, String)> {
        BINDABLES
            .iter()
            .filter_map(|bindable| {
                let shortcuts = self.overrides.get(bindable.id)?;
                Some((
                    format!("{SETTING_PREFIX}{}", bindable.id),
                    list_text(shortcuts),
                ))
            })
            .collect()
    }

    pub fn without_duplicates(mut self) -> Self {
        let mut seen: Vec<Shortcut> = Vec::new();
        for bindable in &BINDABLES {
            let bindings = self.bindings(bindable).to_vec();
            let kept: Vec<Shortcut> = bindings
                .iter()
                .copied()
                .filter(|shortcut| !seen.contains(shortcut))
                .collect();
            seen.extend(kept.iter().copied());
            if kept != bindings {
                self.set(bindable, kept);
            }
        }
        self
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownAction(id) => write!(formatter, "unknown action {id:?}"),
            Self::InvalidShortcut(value) => write!(formatter, "invalid shortcut {value:?}"),
            Self::TooMany => write!(formatter, "more than {MAX_BINDINGS} shortcuts"),
        }
    }
}

// Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn shortcut(text: &str) -> Shortcut {
        Shortcut::parse(text).unwrap_or_else(|| panic!("{text} does not parse"))
    }

    fn by_id(id: &str) -> &'static Bindable {
        bindable_by_id(id).expect("unknown id")
    }

    // Parsing

    #[test]
    fn shortcuts_parse_and_format_round_trip() {
        for text in [
            "Ctrl+Shift+C",
            "F2",
            "Del",
            "Alt+Enter",
            "Alt+Up",
            "Ctrl+Tab",
            "Ctrl+Shift+Tab",
            "Shift+F10",
            "Menu",
            "Ctrl+Plus",
            "Ctrl+Comma",
            "Ctrl+-",
            "Ctrl+Alt+F24",
            "Ctrl+1",
        ] {
            assert_eq!(shortcut(text).to_string(), text);
        }
        assert_eq!(shortcut(" ctrl + shift + c ").to_string(), "Ctrl+Shift+C");
        assert_eq!(shortcut("Shift+Ctrl+Delete").to_string(), "Ctrl+Shift+Del");
        assert_eq!(shortcut("control+k"), shortcut("Ctrl+K"));
        assert_eq!(shortcut("PgDn").key, KeyCode::Named(Named::PageDown));
    }

    #[test]
    fn broken_shortcuts_do_not_parse() {
        for text in [
            "",
            "Ctrl+",
            "Ctrl+Ctrl+K",
            "Hyper+K",
            "Ctrl+KK",
            "F0",
            "F25",
            "Ctrl++",
            "+",
            "Ctrl+,",
        ] {
            assert_eq!(Shortcut::parse(text), None, "{text}");
        }
    }

    #[test]
    fn lists_hold_up_to_two_unique_shortcuts() {
        assert_eq!(
            parse_list("Alt+Up, Backspace"),
            Some(vec![shortcut("Alt+Up"), shortcut("Backspace")])
        );
        assert_eq!(parse_list(""), Some(Vec::new()));
        assert_eq!(parse_list("F2, F2"), Some(vec![shortcut("F2")]));
        assert_eq!(parse_list("F2, nonsense"), None);
        assert_eq!(
            list_text(&[shortcut("F2"), shortcut("Ctrl+R")]),
            "F2, Ctrl+R"
        );
    }

    #[test]
    fn key_events_become_shortcuts() {
        let from = |key: Key, modifiers| Shortcut::from_key(&key, modifiers);
        assert_eq!(
            from(
                Key::Character("C".into()),
                Modifiers::CTRL | Modifiers::SHIFT
            ),
            Some(shortcut("Ctrl+Shift+C"))
        );
        assert_eq!(
            from(Key::Named(Named::F2), Modifiers::default()),
            Some(shortcut("F2"))
        );
        assert_eq!(from(Key::Named(Named::Shift), Modifiers::SHIFT), None);
        assert_eq!(from(Key::Character("ab".into()), Modifiers::CTRL), None);
    }

    // Display

    #[test]
    fn display_uses_localised_names() {
        let english = crate::i18n::load("en");
        let german = crate::i18n::load("de");
        assert_eq!(shortcut("Ctrl+Shift+C").display(&english), "Ctrl+Shift+C");
        assert_eq!(shortcut("Ctrl+Shift+C").display(&german), "Strg+Umschalt+C");
        assert_eq!(shortcut("Alt+Up").display(&german), "Alt+↑");
        assert_eq!(shortcut("Del").display(&english), "Del");
        assert_eq!(shortcut("Del").display(&german), "Entf");
        assert_eq!(shortcut("Ctrl+Plus").display(&english), "Ctrl++");
        assert_eq!(shortcut("Shift+F10").display(&german), "Umschalt+F10");
    }

    // Rules

    #[test]
    fn reserved_and_bare_keys_are_rejected() {
        let rename = by_id("file.rename");
        let palette = by_id("app.command_palette");
        for text in [
            "Tab",
            "Shift+Tab",
            "Esc",
            "Ctrl+Esc",
            "Alt+F4",
            "Ctrl+C",
            "Ctrl+V",
            "Ctrl+Z",
            "Shift+Del",
            "Shift+Home",
            "Shift+PageDown",
            "Up",
        ] {
            assert_eq!(
                shortcut(text).check(rename),
                Err(Rejection::Reserved),
                "{text}"
            );
        }
        for text in ["R", "Shift+R", "Enter", "Space", "Backspace", "Shift+Enter"] {
            assert_eq!(
                shortcut(text).check(rename),
                Err(Rejection::NeedsModifier),
                "{text}"
            );
        }
        for text in [
            "F6",
            "Shift+F2",
            "Del",
            "Menu",
            "Ctrl+R",
            "Alt+R",
            "Ctrl+Shift+Up",
            "Alt+Down",
        ] {
            assert_eq!(shortcut(text).check(rename), Ok(()), "{text}");
        }
        for text in [
            "Ctrl+A",
            "Del",
            "Ctrl+Alt+Q",
            "Alt+Left",
            "Ctrl+Left",
            "Ctrl+Backspace",
        ] {
            assert_eq!(
                shortcut(text).check(palette),
                Err(Rejection::Reserved),
                "{text}"
            );
        }
        assert_eq!(shortcut("Ctrl+P").check(palette), Ok(()));
        assert_eq!(shortcut("F1").check(palette), Ok(()));
    }

    // Keymap

    #[test]
    fn the_table_has_unique_ids_labels_and_defaults() {
        let mut seen = Vec::new();
        for bindable in &BINDABLES {
            assert!(!seen.contains(&bindable.id), "{}", bindable.id);
            seen.push(bindable.id);
            assert!(bindable.defaults.len() <= MAX_BINDINGS);
            assert_eq!(
                bindable_for(&bindable.action).map(|b| b.id),
                Some(bindable.id)
            );
        }
        let keymap = Keymap::default();
        let all: Vec<Shortcut> = BINDABLES
            .iter()
            .flat_map(|bindable| keymap.bindings(bindable).iter().copied())
            .collect();
        for (index, shortcut) in all.iter().enumerate() {
            assert!(!all[index + 1..].contains(shortcut), "{shortcut} twice");
        }
        let english = crate::i18n::load("en");
        for bindable in &BINDABLES {
            assert_ne!(english.get(bindable.label), bindable.label);
        }
    }

    #[test]
    fn assigning_a_taken_shortcut_moves_it() {
        let mut keymap = Keymap::default();
        let rename = by_id("file.rename");
        let compare = by_id("folder.compare");
        assert_eq!(
            keymap.owner(&shortcut("Ctrl+D")).map(|b| b.id),
            Some(compare.id)
        );
        keymap.assign(rename, vec![shortcut("Ctrl+D")]);
        assert_eq!(keymap.bindings(rename), [shortcut("Ctrl+D")]);
        assert!(keymap.bindings(compare).is_empty());
        assert_eq!(keymap.action_for(&shortcut("Ctrl+D")), Some(Action::Rename));
        assert_eq!(keymap.action_for(&shortcut("F2")), None);

        keymap.reset(compare);
        assert_eq!(keymap.bindings(compare), [shortcut("Ctrl+D")]);
        assert!(keymap.bindings(rename).is_empty());
        assert!(keymap.is_customised(rename));
        keymap.reset_all();
        assert_eq!(keymap, Keymap::default());
        assert!(keymap.entries().is_empty());
    }

    #[test]
    fn setting_the_defaults_again_drops_the_override() {
        let mut keymap = Keymap::default();
        let up = by_id("folder.up");
        keymap.set(up, vec![shortcut("Alt+Up")]);
        assert!(keymap.is_customised(up));
        keymap.set(up, up.defaults.to_vec());
        assert!(!keymap.is_customised(up));
    }

    #[test]
    fn entries_round_trip_and_reject_nonsense() {
        let mut keymap = Keymap::default();
        keymap.assign(by_id("file.copy_path"), vec![shortcut("Ctrl+Alt+C")]);
        keymap.assign(by_id("folder.compare"), Vec::new());
        keymap.assign(
            by_id("folder.up"),
            vec![shortcut("Backspace"), shortcut("Alt+Up")],
        );
        let entries = keymap.entries();
        assert_eq!(
            entries,
            [
                ("shortcut.folder.compare".to_string(), String::new()),
                (
                    "shortcut.folder.up".to_string(),
                    "Backspace, Alt+Up".to_string()
                ),
                (
                    "shortcut.file.copy_path".to_string(),
                    "Ctrl+Alt+C".to_string()
                ),
            ]
        );
        let mut loaded = Keymap::default();
        for (key, value) in &entries {
            let id = key.strip_prefix(SETTING_PREFIX).expect("no prefix");
            loaded.load_entry(id, value).expect("loading failed");
        }
        assert_eq!(loaded, keymap);

        assert!(matches!(
            loaded.load_entry("file.fly", "F9"),
            Err(ParseError::UnknownAction(_))
        ));
        assert!(matches!(
            loaded.load_entry("file.rename", "Ctrl+Nope"),
            Err(ParseError::InvalidShortcut(_))
        ));
        assert_eq!(
            loaded.load_entry("file.rename", "F6, F7, F8"),
            Err(ParseError::TooMany)
        );
    }

    #[test]
    fn duplicates_from_the_file_keep_the_first_owner() {
        let mut keymap = Keymap::default();
        keymap
            .load_entry("file.rename", "Ctrl+K")
            .expect("loading failed");
        let keymap = keymap.without_duplicates();
        assert_eq!(
            keymap.action_for(&shortcut("Ctrl+K")),
            Some(Action::CommandPalette)
        );
        assert!(keymap.bindings(by_id("file.rename")).is_empty());
    }
}
