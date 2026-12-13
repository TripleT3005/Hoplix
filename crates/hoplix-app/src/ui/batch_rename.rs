use hoplix_core::{CaseChange, CaseScope, RowStatus, shown_name};
use iced::widget::{
    Column, Space, button, checkbox, column, container, pick_list, progress_bar, row, scrollable,
    text, text_input,
};
use iced::{Alignment, Color, Element, Length, Theme};

use crate::app::{Hoplix, Message};
use crate::batch_rename::{BatchRenameDialog, BatchRenameMessage, PATTERN_INPUT_ID, PLACEHOLDERS};
use crate::i18n::Strings;
use crate::theme;
use crate::ui::{self, Choice, menu};

// Constants

const PREVIEW_LIMIT: usize = 500;
const RESERVED_HEIGHT: f32 = 405.0;
const NOTICE_HEIGHT: f32 = 44.0;
const MIN_TABLE_HEIGHT: f32 = 64.0;
const MAX_TABLE_HEIGHT: f32 = 320.0;
const DONE_HEIGHT: f32 = 90.0;
const NUMBER_WIDTH: f32 = 52.0;
const STATUS_WIDTH: f32 = 150.0;
const SMALL: f32 = 13.0;
const CASES: [(CaseChange, &str); 4] = [
    (CaseChange::Unchanged, "rename.case.unchanged"),
    (CaseChange::Lower, "rename.case.lower"),
    (CaseChange::Upper, "rename.case.upper"),
    (CaseChange::Title, "rename.case.title"),
];
const SCOPES: [(CaseScope, &str); 3] = [
    (CaseScope::Both, "rename.scope.both"),
    (CaseScope::Name, "rename.scope.name"),
    (CaseScope::Extension, "rename.scope.extension"),
];

// Dialog

pub fn title(app: &Hoplix, dialog: &BatchRenameDialog) -> String {
    app.strings.format(
        "rename.title",
        &[("count", &dialog.sources.len().to_string())],
    )
}

pub fn body<'a>(app: &'a Hoplix, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    if let Some(run) = &dialog.run {
        let key = if run.undo {
            "rename.undoing"
        } else {
            "rename.progress"
        };
        let total = run.steps.len().max(1);
        let shown = (run.done + 1).min(total);
        return column![
            text(strings.format(
                key,
                &[("done", &shown.to_string()), ("total", &total.to_string())]
            ))
            .size(SMALL),
            progress_bar(0.0..=1.0, run.done as f32 / total as f32).girth(6),
        ]
        .spacing(8)
        .into();
    }
    if dialog.failure.is_some() {
        return failure_body(strings, dialog);
    }
    column![options(strings, dialog), preview(app, dialog)]
        .spacing(10)
        .into()
}

pub fn buttons<'a>(app: &'a Hoplix, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    let mut buttons = row![Space::new().width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center);
    if dialog.is_busy() {
        let stopping = dialog.run.as_ref().is_some_and(|run| run.stopping);
        return buttons
            .push(
                button(text(strings.get("rename.stop")))
                    .style(theme::secondary_button)
                    .on_press_maybe((!stopping).then_some(Message::DialogCancelled)),
            )
            .into();
    }
    if dialog.failure.is_some() {
        buttons = buttons.push(
            button(text(strings.get("rename.close")))
                .style(theme::secondary_button)
                .on_press(Message::DialogCancelled),
        );
        if dialog.can_undo() {
            buttons = buttons.push(
                button(text(strings.get("rename.undo")))
                    .style(theme::primary_button)
                    .on_press(Message::BatchRename(BatchRenameMessage::Undo)),
            );
        }
        return buttons.into();
    }
    row![container(summary(strings, dialog)).width(Length::Fill)]
        .spacing(8)
        .align_y(Alignment::Center)
        .push(
            button(text(strings.get("dialog.cancel")))
                .style(theme::secondary_button)
                .on_press(Message::DialogCancelled),
        )
        .push(
            button(text(strings.get("rename.apply")))
                .style(theme::primary_button)
                .on_press_maybe(dialog.can_confirm().then_some(Message::DialogConfirmed)),
        )
        .into()
}

// Options

fn send(message: BatchRenameMessage) -> Message {
    Message::BatchRename(message)
}

fn label(content: &str) -> iced::widget::Text<'_> {
    text(content).size(SMALL)
}

fn options<'a>(strings: &'a Strings, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let submit = dialog.can_confirm().then_some(Message::DialogConfirmed);
    let mut inserts = row![].spacing(4);
    for placeholder in PLACEHOLDERS {
        inserts = inserts.push(menu::tip(
            button(text(placeholder).size(12).font(iced::Font::MONOSPACE))
                .padding([4, 6])
                .style(theme::secondary_button)
                .on_press(send(BatchRenameMessage::Insert(placeholder))),
            strings.format("rename.insert", &[("placeholder", placeholder)]),
        ));
    }
    let pattern = column![
        label(strings.get("rename.pattern")),
        row![
            text_input(hoplix_core::DEFAULT_RENAME_PATTERN, &dialog.pattern)
                .id(PATTERN_INPUT_ID)
                .on_input(|value| send(BatchRenameMessage::Pattern(value)))
                .on_submit_maybe(submit.clone())
                .size(SMALL)
                .padding(6),
            inserts,
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        text(strings.get("rename.pattern_hint")).size(12),
    ]
    .spacing(4);
    let replace = row![
        column![
            label(strings.get("rename.find")),
            text_input(strings.get("rename.find_hint"), &dialog.find)
                .on_input(|value| send(BatchRenameMessage::Find(value)))
                .on_submit_maybe(submit.clone())
                .size(SMALL)
                .padding(6),
        ]
        .spacing(4)
        .width(Length::Fill),
        column![
            label(strings.get("rename.replace")),
            text_input("", &dialog.replace)
                .on_input(|value| send(BatchRenameMessage::Replace(value)))
                .on_submit_maybe(submit)
                .size(SMALL)
                .padding(6),
        ]
        .spacing(4)
        .width(Length::Fill),
    ]
    .spacing(8);
    let toggles = row![
        checkbox(dialog.case_sensitive)
            .label(strings.get("rename.case_sensitive"))
            .text_size(SMALL)
            .on_toggle(|value| send(BatchRenameMessage::CaseSensitive(value))),
        checkbox(dialog.first_only)
            .label(strings.get("rename.first_only"))
            .text_size(SMALL)
            .on_toggle(|value| send(BatchRenameMessage::FirstOnly(value))),
    ]
    .spacing(16);
    let number = |value: &'a str, message: fn(String) -> BatchRenameMessage| {
        text_input("", value)
            .on_input(move |value| send(message(value)))
            .size(SMALL)
            .padding(4)
            .width(NUMBER_WIDTH)
    };
    let counter = row![
        label(strings.get("rename.counter")),
        label(strings.get("rename.counter_start")),
        number(&dialog.counter_start, BatchRenameMessage::CounterStart),
        label(strings.get("rename.counter_step")),
        number(&dialog.counter_step, BatchRenameMessage::CounterStep),
        label(strings.get("rename.counter_padding")),
        number(&dialog.counter_padding, BatchRenameMessage::CounterPadding),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let cases = choices(strings, &CASES);
    let scopes = choices(strings, &SCOPES);
    let case = row![
        label(strings.get("rename.case")),
        pick_list(
            cases.clone(),
            selected(&cases, dialog.case),
            |choice: Choice<CaseChange>| send(BatchRenameMessage::Case(choice.value))
        )
        .text_size(SMALL)
        .padding([4, 8]),
        pick_list(
            scopes.clone(),
            selected(&scopes, dialog.case_scope),
            |choice: Choice<CaseScope>| send(BatchRenameMessage::Scope(choice.value))
        )
        .text_size(SMALL)
        .padding([4, 8]),
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    let mut options = column![pattern, replace, toggles, counter, case].spacing(8);
    if dialog.counter().is_none() {
        options = options.push(ui::notice(
            strings.get("rename.counter_invalid").to_string(),
        ));
    }
    options.into()
}

fn choices<T: Copy>(strings: &Strings, items: &[(T, &str)]) -> Vec<Choice<T>> {
    items
        .iter()
        .map(|(value, key)| Choice {
            value: *value,
            label: strings.get(key).to_string(),
        })
        .collect()
}

fn selected<T: Copy + PartialEq>(choices: &[Choice<T>], value: T) -> Option<Choice<T>> {
    choices.iter().find(|choice| choice.value == value).cloned()
}

// Preview

fn status_key(status: RowStatus) -> &'static str {
    match status {
        RowStatus::Unchanged => "rename.status.unchanged",
        RowStatus::Ready => "rename.status.ready",
        RowStatus::Duplicate => "rename.status.duplicate",
        RowStatus::Exists => "rename.status.exists",
        RowStatus::InvalidName => "rename.status.invalid",
        RowStatus::MissingDate => "rename.status.missing_date",
    }
}

fn status_color(theme: &Theme, status: RowStatus) -> Option<Color> {
    let palette = theme.extended_palette();
    match status {
        RowStatus::Unchanged => Some(theme::muted_text(theme)),
        RowStatus::Ready => None,
        _ => Some(palette.danger.base.color),
    }
}

fn table_height(app: &Hoplix, dialog: &BatchRenameDialog) -> f32 {
    let reserved = if dialog.counter().is_none() {
        RESERVED_HEIGHT + NOTICE_HEIGHT
    } else {
        RESERVED_HEIGHT
    };
    (app.window.height - reserved).clamp(MIN_TABLE_HEIGHT, MAX_TABLE_HEIGHT)
}

fn cell<'a>(content: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(text(content).size(12).wrapping(text::Wrapping::None))
        .width(Length::FillPortion(1))
        .clip(true)
        .into()
}

fn preview<'a>(app: &'a Hoplix, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    let header = row![
        cell(strings.get("rename.column.old")),
        cell(strings.get("rename.column.new")),
        container(text(strings.get("rename.column.status")).size(12)).width(STATUS_WIDTH),
    ]
    .spacing(8)
    .padding(iced::Padding::ZERO.right(16).left(4));
    let rows = dialog
        .plan
        .rows
        .iter()
        .take(PREVIEW_LIMIT)
        .enumerate()
        .map(|(index, planned)| {
            let status = planned.status;
            let line = row![
                cell(shown_name(&planned.old)),
                cell(shown_name(&planned.new)),
                container(
                    text(strings.get(status_key(status)))
                        .size(12)
                        .wrapping(text::Wrapping::None)
                        .style(move |theme: &Theme| text::Style {
                            color: status_color(theme, status),
                        }),
                )
                .width(STATUS_WIDTH)
                .clip(true),
            ]
            .spacing(8);
            container(line)
                .padding([1, 4])
                .width(Length::Fill)
                .style(move |theme: &Theme| theme::row(theme, false, index % 2 == 0))
                .into()
        });
    let mut list = Column::with_children(rows);
    if dialog.plan.rows.len() > PREVIEW_LIMIT {
        let more = (dialog.plan.rows.len() - PREVIEW_LIMIT).to_string();
        list = list.push(text(strings.format("sync.preview.more", &[("count", &more)])).size(12));
    }
    column![
        header,
        container(
            scrollable(list.padding(iced::Padding::ZERO.right(12)))
                .height(table_height(app, dialog))
        )
        .padding(4)
        .width(Length::Fill)
        .style(container::rounded_box),
    ]
    .spacing(4)
    .into()
}

fn summary<'a>(strings: &'a Strings, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let errors = dialog
        .plan
        .rows
        .iter()
        .filter(|row| row.status.is_error())
        .count();
    if errors > 0 {
        return ui::warning(
            strings.format("rename.summary_errors", &[("errors", &errors.to_string())]),
        );
    }
    text(strings.format(
        "rename.summary",
        &[
            ("changes", &dialog.plan.changes().to_string()),
            ("count", &dialog.plan.rows.len().to_string()),
        ],
    ))
    .size(SMALL)
    .into()
}

// Failure

fn failure_body<'a>(strings: &'a Strings, dialog: &'a BatchRenameDialog) -> Element<'a, Message> {
    let Some(failure) = &dialog.failure else {
        return Space::new().into();
    };
    let message = match (&failure.error, failure.undo) {
        (Some(error), false) => strings.format(
            "rename.failed",
            &[("detail", &ui::error_text(strings, error))],
        ),
        (Some(error), true) => strings.format(
            "rename.undo_failed",
            &[("detail", &ui::error_text(strings, error))],
        ),
        (None, false) => strings.get("rename.stopped").to_string(),
        (None, true) => strings.get("rename.undo_stopped").to_string(),
    };
    let mut body = column![ui::warning(message)].spacing(8);
    if failure.renamed.is_empty() {
        return body
            .push(label(strings.get("rename.nothing_renamed")))
            .into();
    }
    let lines = failure.renamed.iter().map(|(old, current)| {
        text(format!("{} → {}", shown_name(old), shown_name(current)))
            .size(12)
            .wrapping(text::Wrapping::WordOrGlyph)
            .into()
    });
    body = body.push(label(strings.get("rename.renamed"))).push(
        container(
            scrollable(Column::with_children(lines).padding(iced::Padding::ZERO.right(12)))
                .height(DONE_HEIGHT),
        )
        .padding(6)
        .width(Length::Fill)
        .style(container::rounded_box),
    );
    body.into()
}
