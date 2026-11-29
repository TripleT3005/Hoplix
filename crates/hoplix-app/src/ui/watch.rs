use iced::widget::{button, checkbox, column, container, pick_list, row, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::{Hoplix, Message, TabId};
use crate::theme;
use crate::ui::{self, Choice};
use crate::watch::{WatchDialog, WatchMessage};

// Constants

const LABEL_WIDTH: f32 = 130.0;
const INTERVAL_WIDTH: f32 = 56.0;
const INDICATOR_WIDTH: f32 = 460.0;
const DEFAULT_PLACEHOLDER: &str = hoplix_core::DEFAULT_WATCH_EXCLUDE;

// Dialog

pub fn body<'a>(app: &'a Hoplix, dialog: &'a WatchDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    let local = folder_row(
        strings.get("watch.local"),
        &dialog.local_choices,
        dialog.local,
        strings.get("watch.choose_local"),
        WatchMessage::Local,
    );
    let remote = folder_row(
        strings.get("watch.remote"),
        &dialog.remote_choices,
        dialog.remote,
        strings.get("watch.choose_remote"),
        WatchMessage::Remote,
    );
    let interval = row![
        text(strings.get("watch.interval")).size(13),
        text_input("", &dialog.interval)
            .on_input(|value| Message::Watch(WatchMessage::Interval(value)))
            .size(13)
            .padding(4)
            .width(INTERVAL_WIDTH),
        text(strings.get("watch.seconds")).size(13),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let mut body = column![
        text(strings.get("watch.text")).size(13),
        local,
        remote,
        checkbox(dialog.recursive)
            .label(strings.get("watch.recursive"))
            .text_size(13)
            .on_toggle(|value| Message::Watch(WatchMessage::Recursive(value))),
        interval,
    ]
    .spacing(10);
    if dialog.interval().is_none() {
        body = body.push(ui::notice(
            strings.get("watch.interval_invalid").to_string(),
        ));
    }
    body = body.push(
        column![
            text(strings.get("watch.exclude")).size(13),
            text_input(DEFAULT_PLACEHOLDER, &dialog.exclude)
                .on_input(|value| Message::Watch(WatchMessage::Exclude(value)))
                .size(13)
                .padding(6),
        ]
        .spacing(4),
    );
    body = body.push(
        checkbox(dialog.delete)
            .label(strings.get("watch.delete"))
            .text_size(13)
            .on_toggle(|value| Message::Watch(WatchMessage::Delete(value))),
    );
    if dialog.delete {
        body = body.push(ui::warning(strings.format(
            "watch.delete_warning",
            &[
                ("local", &dialog.local_label()),
                ("remote", &dialog.remote_label()),
            ],
        )));
    }
    body.push(
        checkbox(dialog.upload_differences)
            .label(strings.get("watch.upload_differences"))
            .text_size(13)
            .on_toggle(|value| Message::Watch(WatchMessage::UploadDifferences(value))),
    )
    .into()
}

fn folder_row<'a>(
    label: &'a str,
    choices: &[Choice<TabId>],
    selected: Option<TabId>,
    placeholder: &'a str,
    message: fn(TabId) -> WatchMessage,
) -> Element<'a, Message> {
    let current = choices
        .iter()
        .find(|choice| Some(choice.value) == selected)
        .cloned();
    let value: Element<'a, Message> = match (choices, &current) {
        ([_], Some(choice)) => text(choice.label.clone())
            .size(13)
            .wrapping(text::Wrapping::WordOrGlyph)
            .into(),
        _ => pick_list(choices.to_vec(), current, move |choice| {
            Message::Watch(message(choice.value))
        })
        .placeholder(placeholder)
        .text_size(13)
        .width(Length::Fill)
        .into(),
    };
    row![
        text(label).size(13).width(LABEL_WIDTH),
        container(value).width(Length::Fill),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

// Status bar

pub fn indicator(app: &Hoplix) -> Option<Element<'_, Message>> {
    let watch = app.watch.as_ref()?;
    let strings = &app.strings;
    let mut label = if watch.is_running() {
        strings.format(
            "watch.status",
            &[
                ("local", &watch.local_title),
                ("remote", &watch.remote_title),
            ],
        )
    } else {
        strings.format("watch.starting", &[("folder", &watch.local_title)])
    };
    label.push_str(" · ");
    label.push_str(&strings.format("watch.uploaded", &[("count", &watch.uploaded.to_string())]));
    if watch.waiting() > 0 {
        label.push_str(" · ");
        label
            .push_str(&strings.format("watch.waiting", &[("count", &watch.waiting().to_string())]));
    }
    if watch.failed > 0 {
        label.push_str(" · ");
        label.push_str(&strings.format("watch.failed", &[("count", &watch.failed.to_string())]));
    }
    Some(
        row![
            container(text(label).size(13).wrapping(text::Wrapping::None))
                .max_width(INDICATOR_WIDTH)
                .clip(true),
            button(text(strings.get("watch.stop")).size(13))
                .padding([0, 6])
                .style(theme::text_button)
                .on_press(Message::Watch(WatchMessage::Stop)),
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into(),
    )
}
