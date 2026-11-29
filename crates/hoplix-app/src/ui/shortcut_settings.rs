use iced::widget::{Column, Space, button, column, container, row, rule, text, text_input};
use iced::{Alignment, Element, Length};

use crate::app::{Hoplix, Message};
use crate::settings_navigation::Section;
use crate::shortcut_editor::{SEARCH_INPUT, ShortcutMessage};
use crate::shortcuts::{Bindable, Context, MAX_BINDINGS, Rejection, bindable_by_id};
use crate::{theme, ui};

// Constants

const BINDINGS_WIDTH: f32 = 170.0;
const ACTIONS_WIDTH: f32 = 250.0;
const ROW_SPACING: f32 = 12.0;
const TEXT_SIZE: u32 = 14;
const HINT_SIZE: u32 = 13;
const BUTTON_PADDING: [u16; 2] = [3, 10];

// Section

pub fn view(app: &Hoplix, stacked: bool) -> Element<'_, Message> {
    let strings = &app.strings;
    let editor = &app.shortcut_editor;
    let search = text_input(strings.get("shortcuts.search"), &editor.query)
        .id(SEARCH_INPUT)
        .on_input(|query| Message::Shortcut(ShortcutMessage::Query(query)))
        .padding(6)
        .width(Length::Fill);
    let reset_all = button(text(strings.get("shortcuts.reset_all")))
        .style(theme::secondary_button)
        .on_press_maybe(
            (!app.settings.shortcuts.is_empty())
                .then_some(Message::Shortcut(ShortcutMessage::ResetAll)),
        );
    let mut rows = Column::new().spacing(4);
    for context in [Context::Global, Context::FileList] {
        let bindables: Vec<&Bindable> = editor
            .visible(app)
            .filter(|bindable| bindable.context == context)
            .collect();
        if bindables.is_empty() {
            continue;
        }
        rows = rows.push(
            container(
                text(strings.get(match context {
                    Context::Global => "shortcuts.context.global",
                    Context::FileList => "shortcuts.context.file_list",
                }))
                .size(HINT_SIZE)
                .style(text::secondary),
            )
            .padding([6, 0]),
        );
        for bindable in bindables {
            rows = rows.push(action_row(app, bindable, stacked));
        }
    }
    if editor.visible(app).next().is_none() {
        rows = rows.push(text(strings.get("shortcuts.no_match")).size(TEXT_SIZE));
    }
    container(
        column![
            text(strings.get(Section::Shortcuts.title_key()))
                .size(18)
                .style(text::primary),
            rule::horizontal(1),
            column![
                row![search, reset_all]
                    .spacing(8)
                    .align_y(Alignment::Center),
                text(strings.get("shortcuts.hint")).size(HINT_SIZE),
                rows,
            ]
            .spacing(12),
        ]
        .spacing(12),
    )
    .id(Section::Shortcuts.id())
    .into()
}

// Rows

fn action_row<'a>(
    app: &'a Hoplix,
    bindable: &'static Bindable,
    stacked: bool,
) -> Element<'a, Message> {
    let strings = &app.strings;
    let editor = &app.shortcut_editor;
    let keymap = &app.settings.shortcuts;
    let bindings = keymap.bindings(bindable);
    let capturing = editor.capture.filter(|capture| capture.id == bindable.id);
    let current: Element<'a, Message> = if capturing.is_some() {
        text(strings.get("shortcuts.press"))
            .size(TEXT_SIZE)
            .style(text::primary)
            .into()
    } else if bindings.is_empty() {
        text(strings.get("shortcuts.unassigned"))
            .size(TEXT_SIZE)
            .style(text::secondary)
            .into()
    } else {
        text(
            bindings
                .iter()
                .map(|shortcut| shortcut.display(strings))
                .collect::<Vec<_>>()
                .join(", "),
        )
        .size(TEXT_SIZE)
        .into()
    };
    let small = |key: &str, message: ShortcutMessage| {
        button(text(strings.get(key).to_string()).size(HINT_SIZE))
            .padding(BUTTON_PADDING)
            .style(theme::secondary_button)
            .on_press(Message::Shortcut(message))
    };
    let mut actions = row![].spacing(6).align_y(Alignment::Center);
    if capturing.is_some() {
        actions = actions.push(small("shortcuts.cancel", ShortcutMessage::Cancel));
    } else {
        actions = actions.push(small(
            "shortcuts.change",
            ShortcutMessage::Change(bindable.id),
        ));
        if bindings.len() == 1 && MAX_BINDINGS > 1 {
            actions = actions.push(small("shortcuts.add", ShortcutMessage::Add(bindable.id)));
        }
        if keymap.is_customised(bindable) {
            actions = actions.push(small(
                "shortcuts.reset",
                ShortcutMessage::Reset(bindable.id),
            ));
        }
    }
    let label = text(strings.get(bindable.label)).size(TEXT_SIZE);
    let line: Element<'a, Message> = if stacked {
        column![
            label,
            row![container(current).width(Length::Fill), actions]
                .spacing(ROW_SPACING)
                .align_y(Alignment::Center),
        ]
        .spacing(4)
        .into()
    } else {
        row![
            label.width(Length::Fill),
            container(current).width(BINDINGS_WIDTH),
            container(actions).width(ACTIONS_WIDTH),
        ]
        .spacing(ROW_SPACING)
        .align_y(Alignment::Center)
        .into()
    };
    let mut content = column![line].spacing(6);
    if let Some(refusal) = editor.refusal.filter(|refusal| refusal.id == bindable.id) {
        let shortcut = refusal.shortcut.display(strings);
        let key = match refusal.reason {
            Rejection::Reserved => "shortcuts.reserved",
            Rejection::NeedsModifier => "shortcuts.needs_modifier",
        };
        content = content.push(ui::warning(strings.format(key, &[("shortcut", &shortcut)])));
    }
    if let Some(conflict) = editor
        .conflict
        .filter(|conflict| conflict.capture.id == bindable.id)
    {
        let owner =
            bindable_by_id(conflict.owner).map_or(conflict.owner, |owner| strings.get(owner.label));
        let shortcut = conflict.shortcut.display(strings);
        content = content.push(
            container(
                column![
                    text(strings.format(
                        "shortcuts.conflict",
                        &[("shortcut", &shortcut), ("action", owner)],
                    ))
                    .size(HINT_SIZE),
                    row![
                        button(text(strings.get("shortcuts.replace")).size(HINT_SIZE))
                            .padding(BUTTON_PADDING)
                            .on_press(Message::Shortcut(ShortcutMessage::Replace)),
                        button(text(strings.get("shortcuts.keep")).size(HINT_SIZE))
                            .padding(BUTTON_PADDING)
                            .style(theme::secondary_button)
                            .on_press(Message::Shortcut(ShortcutMessage::KeepExisting)),
                        Space::new().width(Length::Fill),
                    ]
                    .spacing(8),
                ]
                .spacing(8),
            )
            .padding([6, 10])
            .width(Length::Fill)
            .style(theme::highlight),
        );
    }
    if capturing.is_some() {
        return container(content)
            .padding([4, 8])
            .width(Length::Fill)
            .style(theme::highlight)
            .into();
    }
    content.into()
}
