mod accent;
mod batch_rename;
mod browser;
mod compare;
mod connect_page;
mod context_menu;
mod dialog;
mod edits;
mod exchange;
mod file_list;
mod folder_chooser;
mod keys;
pub mod menu;
mod palette;
mod preview;
mod quick_connect;
mod rows;
mod settings_page;
mod shortcut_settings;
mod sites_page;
mod transfers;
mod watch;

use std::fmt;

use hoplix_core::{
    AGENT_EMPTY, AGENT_MISSING, AGENT_REJECTED, ANONYMOUS_USER, Error, ErrorKind, PROMPT_CANCELLED,
    PROMPT_UNAVAILABLE, Reason, SERVER_CLOSED, revealed_name, shown_name,
};
use iced::widget::{Space, button, column, container, responsive, row, stack, text};
use iced::{Alignment, Element, Length};

use crate::app::{Hoplix, LoadState, MenuId, MenuMessage, Message, Page, Tab, TabId};
use crate::i18n::Strings;
use crate::theme;
use crate::updates::UpdateMessage;

// Constants

pub const OVERFLOW_LABEL: &str = "…";
pub const DIALOG_ID: &str = "dialog";
const BAR_SPACING: f32 = 8.0;
const BUTTON_PADDING: f32 = 20.0;
const BUTTON_CHAR_WIDTH: f32 = 16.0 * 0.6;
const SITES_KEY: &str = "sites.open";

#[cfg(test)]
pub use accent::{CUSTOM_SWATCH_ID, HEX_INPUT_ID as ACCENT_HEX_ID, swatch_id};
pub use dialog::{dialog_input_id, focus_id, focus_input};
#[cfg(test)]
pub use file_list::{REFRESH_LABEL, UP_LABEL};
#[cfg(test)]
pub use folder_chooser::PATH_INPUT_ID as FOLDER_CHOOSER_PATH_ID;
#[cfg(test)]
pub use quick_connect::ARROW_LABEL as SITES_MENU_LABEL;
#[cfg(test)]
pub use settings_page::SCROLL_ID as SETTINGS_SCROLL_ID;
#[cfg(test)]
pub use settings_page::SECRETS_PICKER_ID;
#[cfg(test)]
pub use sites_page::EDITOR_SCROLL_ID;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice<T> {
    pub value: T,
    pub label: String,
}

impl<T> fmt::Display for Choice<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.label)
    }
}

// Layout

pub fn view(app: &Hoplix) -> Element<'_, Message> {
    let body = match app.page {
        Page::Browser => browser::view(app),
        Page::Connect => connect_page::view(app),
        Page::Sites => sites_page::view(app),
        Page::Settings => settings_page::view(app),
    };
    let mut base = column![
        top_bar(app),
        container(body).width(Length::Fill).height(Length::Fill),
    ];
    if let Some(panel) = edits::view(app) {
        base = base.push(panel);
    }
    if let Some(panel) = transfers::view(app) {
        base = base.push(panel);
    }
    let base = base.push(status_bar(app));
    // The root stays a stack with the same children, so opening a dialog keeps the widget
    // state of the main window (scroll offsets, focus) instead of rebuilding it.
    let overlay = match (&app.dialog, &app.palette) {
        (Some(current), _) => dialog::view(app, current),
        (None, Some(palette)) => palette::view(app, palette),
        (None, None) => Space::new().into(),
    };
    stack![base, overlay].into()
}

fn top_bar(app: &Hoplix) -> Element<'_, Message> {
    let strings = &app.strings;
    let actions: Element<'_, Message> = if app.page == Page::Browser {
        responsive(move |size| top_bar_actions(app, size.width))
            .height(Length::Shrink)
            .into()
    } else {
        row![
            Space::new().width(Length::Fill),
            button(text(strings.get("settings.back")))
                .style(theme::text_button)
                .on_press(Message::ShowPage(Page::Browser)),
        ]
        .into()
    };
    container(actions)
        .padding([6, 12])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}

fn top_bar_actions(app: &Hoplix, width: f32) -> Element<'_, Message> {
    let strings = &app.strings;
    let items: [(&str, Message, ButtonStyle); 4] = [
        (
            "connect.open",
            Message::ShowPage(Page::Connect),
            theme::primary_button,
        ),
        (
            SITES_KEY,
            Message::ShowPage(Page::Sites),
            theme::secondary_button,
        ),
        (
            "settings.open",
            Message::ShowPage(Page::Settings),
            theme::text_button,
        ),
        (
            "command.open",
            Message::RunAction(crate::commands::Action::CommandPalette),
            theme::text_button,
        ),
    ];
    let widths: Vec<f32> = items
        .iter()
        .map(|(key, _, _)| match *key {
            SITES_KEY => quick_connect::split_button_width(app),
            key => button_width(strings.get(key)),
        })
        .collect();
    let fixed = compare::top_bar_width(app);
    let needed = |shown: usize| {
        let overflow = if shown < items.len() {
            button_width(OVERFLOW_LABEL) + BAR_SPACING
        } else {
            0.0
        };
        fixed
            + widths[..shown]
                .iter()
                .map(|width| width + BAR_SPACING)
                .sum::<f32>()
            + overflow
    };
    let shown = (1..=items.len())
        .rev()
        .find(|shown| needed(*shown) <= width)
        .unwrap_or(1);
    let mut bar = row![
        Space::new().width(Length::Fill),
        compare::top_bar_control(app)
    ]
    .spacing(BAR_SPACING)
    .align_y(Alignment::Center);
    let mut hidden = Vec::new();
    let mut sites_hidden = false;
    for (index, (key, message, style)) in items.into_iter().enumerate() {
        let label = strings.get(key);
        if index >= shown {
            sites_hidden |= key == SITES_KEY;
            hidden.push(menu::item(label, Some(message)));
        } else if key == SITES_KEY {
            bar = bar.push(quick_connect::split_button(app));
        } else {
            bar = bar.push(
                button(text(label).wrapping(text::Wrapping::None))
                    .style(style)
                    .on_press(message),
            );
        }
    }
    if sites_hidden {
        hidden.extend(quick_connect::overflow_entries(app));
    }
    if !hidden.is_empty() {
        let open = (app.menu == Some(MenuId::TopBar)).then(|| menu::list(hidden));
        bar = bar.push(menu::drop_down(
            menu::tip(
                button(text(OVERFLOW_LABEL))
                    .style(theme::text_button)
                    .on_press(Message::Menu(MenuMessage::Toggle(MenuId::TopBar))),
                strings.get("menu.more"),
            ),
            open,
        ));
    }
    bar.into()
}

type ButtonStyle = fn(&iced::Theme, button::Status) -> button::Style;

pub fn button_width(label: &str) -> f32 {
    BUTTON_PADDING + label.chars().count() as f32 * BUTTON_CHAR_WIDTH
}

fn status_bar(app: &Hoplix) -> Element<'_, Message> {
    let strings = &app.strings;
    let status = app
        .notice
        .clone()
        .or_else(|| pointer_hint(app))
        .or_else(|| {
            app.connect_form
                .connecting
                .then(|| strings.get("connect.connecting").to_string())
        })
        .or_else(|| app.sync_status())
        .or_else(|| (app.page == Page::Browser).then(|| tab_status(app)))
        .unwrap_or_default();
    let mut content = row![text(status).size(13).width(Length::Fill)]
        .spacing(12)
        .align_y(Alignment::Center);
    if let Some(indicator) = watch::indicator(app) {
        content = content.push(indicator);
    }
    if let Some(update) = app.available_update() {
        content = content.push(
            button(text(strings.format("update.hint", &[("version", &update.version)])).size(13))
                .padding([0, 4])
                .style(theme::text_button)
                .on_press(Message::Update(UpdateMessage::OpenReleasePage(update.url))),
        );
    }
    container(content)
        .padding([4, 12])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}

fn pointer_hint(app: &Hoplix) -> Option<String> {
    if app.page != Page::Browser {
        None
    } else if app.drag.as_ref().is_some_and(|drag| drag.moved) {
        Some(app.strings.get("transfer.drag_hint").to_string())
    } else {
        app.file_drop.is_some().then(|| drop_hint(app))
    }
}

fn tab_status(app: &Hoplix) -> String {
    let strings = &app.strings;
    match app.focused_tab() {
        Some(tab) if tab.state == LoadState::Disconnected => {
            strings.get("session.disconnected").to_string()
        }
        Some(tab) if tab.state == LoadState::Loading => {
            strings.format("status.loading", &[("path", &shown_name(&tab.path_input))])
        }
        Some(tab) if tab.is_filtered() => strings.format(
            "status.filtered",
            &[
                ("shown", &tab.visible_count().to_string()),
                ("count", &tab.entries.len().to_string()),
            ],
        ),
        Some(tab) if tab.entries.len() == 1 => strings.get("status.items.one").to_string(),
        Some(tab) => strings.format(
            "status.items.other",
            &[("count", &tab.entries.len().to_string())],
        ),
        None => String::new(),
    }
}

fn drop_hint(app: &Hoplix) -> String {
    let strings = &app.strings;
    let target = app
        .file_drop_target()
        .and_then(|target| crate::file_drop::target_tab(target, &app.panes))
        .and_then(|id| app.tab_by_id(id))
        .filter(|tab| !tab.path.is_empty());
    match target {
        Some(tab) => strings.format("drop.hint", &[("folder", &tab_title(tab))]),
        None => strings.get("drop.unavailable").to_string(),
    }
}

// Shared

pub fn path_input_id(tab: TabId) -> String {
    format!("path-{tab}")
}

pub fn entry_list_id(tab: TabId) -> String {
    format!("entries-{tab}")
}

pub fn filter_input_id(tab: TabId) -> String {
    format!("filter-{tab}")
}

pub fn results_list_id(tab: TabId) -> String {
    format!("results-{tab}")
}

// Names from servers and imported site lists are shown through `shown_name`, as in the CLI: a
// bidi override would show "invoice\u{202E}fdp.exe" as "invoiceexe.pdf". Inputs and operations
// keep the real name.
pub fn tab_title(tab: &Tab) -> String {
    let name = tab.file_system.file_name(&tab.path);
    let title = match (&tab.title, tab.file_system.label()) {
        (Some(title), _) => format!("{title}: {name}"),
        (None, Some(label)) => format!("{label}: {name}"),
        (None, None) => name.to_string(),
    };
    shown_name(&title).into_owned()
}

pub fn error_text(strings: &Strings, error: &Error) -> String {
    if let Some(text) = reason_text(strings, error) {
        return text;
    }
    let key = match error.kind() {
        ErrorKind::NotFound => "error.not_found",
        ErrorKind::PermissionDenied => "error.permission_denied",
        ErrorKind::NotADirectory => "error.not_a_directory",
        ErrorKind::AlreadyExists => "error.already_exists",
        ErrorKind::DirectoryNotEmpty => "error.directory_not_empty",
        ErrorKind::ConnectionFailed => "error.connection_failed",
        ErrorKind::AuthenticationFailed => "error.authentication_failed",
        ErrorKind::InvalidKey => "error.invalid_key",
        ErrorKind::UnknownHostKey => "error.unknown_host_key",
        ErrorKind::HostKeyChanged => "error.host_key_changed",
        ErrorKind::UntrustedCertificate => "error.untrusted_certificate",
        ErrorKind::CertificateChanged => "error.certificate_changed",
        ErrorKind::WrongMasterPassword => "error.wrong_master_password",
        ErrorKind::VaultLocked => "error.vault_locked",
        ErrorKind::SecretStorage => "error.secret_storage",
        ErrorKind::ChecksumMismatch => "error.checksum_mismatch",
        ErrorKind::InsufficientStorage => "error.insufficient_storage",
        ErrorKind::InvalidName => "error.invalid_name",
        ErrorKind::SameFile => "error.same_file",
        ErrorKind::Unsupported => "error.unsupported",
        ErrorKind::Other => "error.other",
    };
    strings.format(key, &[("detail", &shown_name(error.detail()))])
}

fn reason_text(strings: &Strings, error: &Error) -> Option<String> {
    let reason = error.reason()?;
    let address = error.address();
    let (key, name, value) = match reason {
        Reason::HostNotFound => (
            "error.host_not_found",
            "host",
            address
                .map_or(error.detail(), |address| &address.host)
                .to_string(),
        ),
        Reason::TimedOut => ("error.timed_out", "target", target(error)),
        Reason::Refused => ("error.refused", "target", target(error)),
        Reason::Unreachable => ("error.unreachable", "target", target(error)),
        Reason::NotConnected => ("error.not_connected", "target", target(error)),
    };
    Some(strings.format(key, &[(name, &shown_name(&value))]))
}

fn target(error: &Error) -> String {
    error
        .address()
        .map_or_else(|| error.detail().to_string(), ToString::to_string)
}

pub fn connect_error_text(strings: &Strings, error: &Error, anonymous: bool) -> String {
    let detail = error.detail();
    if anonymous
        && error.kind() == ErrorKind::AuthenticationFailed
        && error.hop().is_none()
        && let Some(target) = detail.strip_prefix(&format!("{ANONYMOUS_USER}@"))
    {
        return strings.format(
            "error.anonymous_refused",
            &[("target", &shown_name(target))],
        );
    }
    if error.kind() == ErrorKind::AuthenticationFailed {
        let agent = [
            (AGENT_MISSING, "error.agent_missing"),
            (AGENT_EMPTY, "error.agent_empty"),
            (AGENT_REJECTED, "error.agent_rejected"),
            (PROMPT_CANCELLED, "error.prompt_cancelled"),
            (PROMPT_UNAVAILABLE, "error.prompt_unavailable"),
        ];
        for (marker, key) in agent {
            if let Some((target, _)) = detail.split_once(&format!(": {marker}")) {
                return strings.format(key, &[("target", &shown_name(target))]);
            }
        }
    }
    if error.kind() == ErrorKind::ConnectionFailed
        && let Some((target, message)) = detail.split_once(&format!(": {SERVER_CLOSED}: "))
    {
        return strings.format(
            "error.server_closed",
            &[
                ("target", &shown_name(target)),
                ("message", &shown_name(message)),
            ],
        );
    }
    let text = error_text(strings, error);
    match error.hop() {
        Some(hop) if error.reason().is_some() || !detail.contains(hop) => strings.format(
            "error.at_hop",
            &[("hop", &shown_name(hop)), ("detail", &text)],
        ),
        _ => text,
    }
}

pub fn notice<'a>(content: String) -> Element<'a, Message> {
    container(text(content).size(13))
        .padding([6, 10])
        .width(Length::Fill)
        .style(theme::notice)
        .into()
}

pub fn warning<'a>(content: String) -> Element<'a, Message> {
    container(text(content).size(13))
        .padding([6, 10])
        .width(Length::Fill)
        .style(theme::warning)
        .into()
}

pub fn hidden_characters_warning<'a>(
    strings: &Strings,
    value: &str,
) -> Option<Element<'a, Message>> {
    revealed_name(value)
        .map(|name| warning(strings.format("operation.hidden_characters", &[("name", &name)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_connections_show_the_server_and_its_reason() {
        let detail = format!("relay@bastion.test: {SERVER_CLOSED}: Please login with relay_user");
        let error = Error::new(ErrorKind::ConnectionFailed, detail).at_hop("relay@bastion.test");
        assert_eq!(
            connect_error_text(&crate::i18n::load("en"), &error, false),
            "relay@bastion.test closed the connection: “Please login with relay_user”"
        );
        assert_eq!(
            connect_error_text(&crate::i18n::load("de"), &error, false),
            "relay@bastion.test hat die Verbindung beendet: „Please login with relay_user“"
        );
        let other = Error::new(ErrorKind::ConnectionFailed, "bastion.test: Disconnected");
        assert!(
            connect_error_text(&crate::i18n::load("en"), &other, false).contains("Disconnected")
        );
    }

    #[test]
    fn failed_connections_name_the_reason_and_the_server() {
        let en = crate::i18n::load("en");
        let de = crate::i18n::load("de");
        let late = Error::timed_out("files.test", 22);
        assert_eq!(
            connect_error_text(&en, &late, false),
            "files.test:22 did not answer in time. The server may be offline or a firewall may be dropping the connection; some servers also block an address for a while after several failed sign-ins."
        );
        assert_eq!(
            connect_error_text(&de, &late, false),
            "files.test:22 hat nicht rechtzeitig geantwortet. Vielleicht ist der Server offline oder eine Firewall verwirft die Verbindung; manche Server sperren eine Adresse auch eine Zeit lang nach mehreren fehlgeschlagenen Anmeldungen."
        );
        let failed = |reason| {
            Error::new(ErrorKind::ConnectionFailed, "::1: os error")
                .at_address("::1", 2121)
                .because(reason)
        };
        assert_eq!(
            error_text(&en, &failed(Reason::Refused)),
            "[::1]:2121 refused the connection. Check the server name and port; no such service may be running there, or a firewall turns the connection away."
        );
        assert_eq!(
            error_text(&de, &failed(Reason::Refused)),
            "[::1]:2121 hat die Verbindung abgelehnt. Prüfe Servername und Port; vielleicht läuft dort kein solcher Dienst oder eine Firewall weist die Verbindung ab."
        );
        assert_eq!(
            error_text(&en, &failed(Reason::HostNotFound)),
            "The server ::1 was not found. Check the name and the network connection."
        );
        assert_eq!(
            error_text(&de, &failed(Reason::Unreachable)),
            "[::1]:2121 ist aus diesem Netzwerk nicht erreichbar. Prüfe die Netzwerkverbindung."
        );
        let offline = Error::new(ErrorKind::ConnectionFailed, "Web").because(Reason::NotConnected);
        assert_eq!(error_text(&en, &offline), "Not connected to Web.");
        assert_eq!(error_text(&de, &offline), "Nicht mit Web verbunden.");
        let plain = Error::new(ErrorKind::ConnectionFailed, "files.test: reset");
        assert_eq!(
            error_text(&en, &plain),
            "The connection failed: files.test: reset"
        );
    }

    #[test]
    fn failures_at_a_proxy_or_jump_host_name_it() {
        let strings = crate::i18n::load("en");
        let proxy = "socks5://proxy.test:1080";
        let refused = Error::new(
            ErrorKind::ConnectionFailed,
            format!("proxy {proxy}: proxy.test:1080: refused"),
        )
        .at_address("proxy.test", 1080)
        .because(Reason::Refused)
        .at_hop(proxy);
        assert!(
            connect_error_text(&strings, &refused, false).starts_with(
                "At socks5://proxy.test:1080: proxy.test:1080 refused the connection."
            ),
            "{}",
            connect_error_text(&strings, &refused, false)
        );
        let jump = Error::timed_out("jump\u{202E}.test", 22).at_hop("hop@jump.test");
        assert!(
            connect_error_text(&strings, &jump, false)
                .starts_with("At hop@jump.test: jump.test:22 did not answer in time."),
            "{}",
            connect_error_text(&strings, &jump, false)
        );
    }

    #[test]
    fn errors_show_server_texts_without_control_and_bidi_characters() {
        let strings = crate::i18n::load("en");
        let missing = Error::new(ErrorKind::NotFound, "/srv/invoice\u{202E}fdp.exe");
        assert_eq!(
            error_text(&strings, &missing),
            "The path does not exist: /srv/invoicefdp.exe"
        );
        let detail = format!("relay\u{2067}@bastion.test: {SERVER_CLOSED}: Use\u{1b}[2J relay");
        let closed = Error::new(ErrorKind::ConnectionFailed, detail).at_hop("relay@bastion.test");
        assert_eq!(
            connect_error_text(&strings, &closed, false),
            r"relay@bastion.test closed the connection: “Use\u{1b}[2J relay”"
        );
        let at_hop = Error::new(ErrorKind::Other, "refused").at_hop("jump\u{202E}.test");
        assert_eq!(
            connect_error_text(&strings, &at_hop, false),
            "At jump.test: Something went wrong: refused"
        );
    }
}
