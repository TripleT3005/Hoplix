use hoplix_core::{ErrorKind, KeyInstall};
use iced::widget::{Column, button, checkbox, column, container, row, text, text_input};
use iced::{Alignment, Element, Font, Length};

use crate::app::{Hoplix, Message};
use crate::key_tools::{
    CopyIdDialog, KEY_COMMENT_INPUT, KEY_CONFIRM_INPUT, KEY_FOLDER_INPUT, KEY_NAME_INPUT,
    KEY_PASSPHRASE_INPUT, KEY_PASSWORD_INPUT, KEY_PUBLIC_INPUT, KeyGenDialog, KeyMessage,
    UploadSignIn,
};
use crate::{theme, ui};

// Constants

const LABEL_WIDTH: f32 = 150.0;
const HINT_SIZE: u32 = 13;

// Generation

pub fn generate_body<'a>(
    app: &'a Hoplix,
    dialog: &'a KeyGenDialog,
) -> (String, Element<'a, Message>, &'static str, bool) {
    let strings = &app.strings;
    let title = strings.get("keys.generate.title").to_string();
    if let Some(generated) = &dialog.generated {
        let mut body = column![
            text(strings.get("keys.generate.done")),
            labeled(
                strings.get("keys.fingerprint"),
                monospace(generated.fingerprint.clone())
            ),
            labeled(
                strings.get("keys.private_file"),
                wrapped(generated.private_path.to_string_lossy().into_owned())
            ),
            labeled(
                strings.get("keys.public_file"),
                wrapped(generated.public_path.to_string_lossy().into_owned())
            ),
            container(monospace(generated.public_line.clone()))
                .padding(8)
                .width(Length::Fill)
                .style(container::rounded_box),
        ]
        .spacing(10);
        body = body.push(hint(strings.get(if dialog.can_copy {
            "keys.generate.next"
        } else {
            "keys.generate.next_other"
        })));
        let confirm = if dialog.can_copy {
            "keys.copy.open"
        } else {
            ""
        };
        return (title, body.into(), confirm, false);
    }

    let enabled = !dialog.busy;
    let submit = dialog.can_confirm().then_some(Message::DialogConfirmed);
    let input =
        |id: &'static str, placeholder: &str, value: &str, build: fn(String) -> KeyMessage| {
            text_input(placeholder, value)
                .id(id)
                .on_input_maybe(enabled.then_some(move |value| Message::Key(build(value))))
                .on_submit_maybe(submit.clone())
                .padding(8)
                .width(Length::Fill)
        };
    let folder = row![
        input(
            KEY_FOLDER_INPUT,
            strings.get("keys.folder"),
            &dialog.folder,
            KeyMessage::Folder
        ),
        ui::menu::tip(
            button(text("…"))
                .style(theme::secondary_button)
                .padding([8, 12])
                .on_press_maybe(enabled.then_some(Message::Key(KeyMessage::ChooseFolder))),
            strings.get("keys.folder.choose"),
        ),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut body = Column::new()
        .spacing(10)
        .push(labeled(strings.get("keys.folder"), folder.into()))
        .push(labeled(
            strings.get("keys.name"),
            input(
                KEY_NAME_INPUT,
                strings.get("keys.name"),
                &dialog.name,
                KeyMessage::Name,
            )
            .into(),
        ))
        .push(labeled(
            strings.get("keys.comment"),
            input(
                KEY_COMMENT_INPUT,
                strings.get("keys.comment"),
                &dialog.comment,
                KeyMessage::Comment,
            )
            .into(),
        ))
        .push(labeled(
            strings.get("keys.passphrase"),
            input(
                KEY_PASSPHRASE_INPUT,
                strings.get("keys.passphrase.placeholder"),
                &dialog.passphrase,
                KeyMessage::Passphrase,
            )
            .secure(true)
            .into(),
        ))
        .push(labeled(
            strings.get("keys.passphrase.confirm"),
            input(
                KEY_CONFIRM_INPUT,
                strings.get("keys.passphrase.confirm"),
                &dialog.confirm,
                KeyMessage::Confirm,
            )
            .secure(true)
            .into(),
        ));
    if dialog.passphrases_differ() {
        body = body.push(hint(strings.get("keys.passphrase.mismatch")));
    } else {
        body = body.push(hint(strings.get("keys.passphrase.hint")));
    }
    let existing = dialog.existing_files();
    if !existing.is_empty() {
        let names = existing
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(", ");
        body = body
            .push(ui::warning(
                strings.format("keys.generate.exists", &[("files", &names)]),
            ))
            .push(
                checkbox(dialog.overwrite)
                    .label(strings.get("keys.generate.overwrite"))
                    .on_toggle_maybe(
                        enabled.then_some(|value| Message::Key(KeyMessage::Overwrite(value))),
                    ),
            );
    }
    if dialog.busy {
        body = body.push(hint(strings.get("keys.generate.working")));
    }
    if let Some(error) = &dialog.error {
        body = body.push(ui::notice(ui::error_text(strings, error)));
    }
    (title, body.into(), "keys.generate.confirm", false)
}

// Upload

pub fn copy_body<'a>(
    app: &'a Hoplix,
    dialog: &'a CopyIdDialog,
) -> (String, Element<'a, Message>, &'static str, bool) {
    let strings = &app.strings;
    let title = strings.get("keys.copy.title").to_string();
    if let Some(installed) = dialog.installed {
        let key = match installed {
            KeyInstall::Added => "keys.copy.added",
            KeyInstall::AlreadyPresent => "keys.copy.present",
        };
        let mut body = column![
            text(strings.format(key, &[("target", &dialog.address)]))
                .wrapping(text::Wrapping::WordOrGlyph)
        ]
        .spacing(10);
        let confirm = if dialog.uses_key {
            ""
        } else {
            body = body.push(hint(strings.get("keys.copy.switch.hint")));
            "keys.copy.switch"
        };
        return (title, body.into(), confirm, false);
    }

    let enabled = !dialog.busy;
    let submit = dialog.can_confirm().then_some(Message::DialogConfirmed);
    let mut body = column![
        text(strings.format("keys.copy.text", &[("target", &dialog.address)]))
            .wrapping(text::Wrapping::WordOrGlyph),
        labeled(
            strings.get("keys.public_file"),
            text_input(strings.get("keys.public_file"), &dialog.public_path)
                .id(KEY_PUBLIC_INPUT)
                .on_input_maybe(
                    enabled.then_some(|value| Message::Key(KeyMessage::PublicPath(value)))
                )
                .on_submit_maybe(submit.clone())
                .padding(8)
                .width(Length::Fill)
                .into(),
        ),
    ]
    .spacing(10);
    body = body.push(match &dialog.fingerprint {
        Some(fingerprint) => labeled(
            strings.get("keys.fingerprint"),
            monospace(fingerprint.clone()),
        ),
        None => hint(strings.get("keys.copy.no_key")),
    });
    match &dialog.sign_in {
        UploadSignIn::Password => {
            body = body.push(labeled(
                strings.get("connect.password"),
                text_input(strings.get("keys.copy.password"), &dialog.password)
                    .id(KEY_PASSWORD_INPUT)
                    .secure(true)
                    .on_input_maybe(
                        enabled.then_some(|value| Message::Key(KeyMessage::Password(value))),
                    )
                    .on_submit_maybe(submit)
                    .padding(8)
                    .width(Length::Fill)
                    .into(),
            ));
        }
        UploadSignIn::Agent => body = body.push(hint(strings.get("keys.copy.with_agent"))),
        UploadSignIn::KeyFile(path) => {
            body = body.push(hint(
                strings.format("keys.copy.with_key", &[("file", path)]),
            ));
        }
    }
    body = body.push(hint(strings.get("keys.copy.hint")));
    if dialog.busy {
        body = body.push(hint(strings.get("keys.copy.working")));
    }
    if let Some(error) = &dialog.error {
        let message = if error.kind() == ErrorKind::UnknownHostKey {
            strings.get("keys.copy.unknown_host").to_string()
        } else {
            ui::connect_error_text(strings, error, false)
        };
        body = body.push(ui::notice(message));
    }
    (title, body.into(), "keys.copy.confirm", false)
}

// Layout helpers

fn labeled<'a>(label: &'a str, control: Element<'a, Message>) -> Element<'a, Message> {
    row![text(label).width(LABEL_WIDTH), control]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
}

fn hint<'a>(content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(content)
        .size(HINT_SIZE)
        .wrapping(text::Wrapping::WordOrGlyph)
        .into()
}

fn monospace<'a>(content: String) -> Element<'a, Message> {
    text(content)
        .font(Font::MONOSPACE)
        .size(HINT_SIZE)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .into()
}

fn wrapped<'a>(content: String) -> Element<'a, Message> {
    text(content)
        .size(HINT_SIZE)
        .wrapping(text::Wrapping::WordOrGlyph)
        .width(Length::Fill)
        .into()
}
