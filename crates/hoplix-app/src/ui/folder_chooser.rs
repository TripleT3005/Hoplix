use hoplix_core::shown_name;
use iced::widget::{
    Column, button, column, container, mouse_area, row, scrollable, text, text_input,
};
use iced::{Alignment, Element, Length};

use crate::app::{Hoplix, Message};
use crate::commands::Action;
use crate::folder_chooser::{ChooserMessage, ChooserState, FolderChooser};
use crate::{theme, ui};

// Constants

const LIST_HEIGHT: f32 = 240.0;
const ROW_PADDING: [u16; 2] = [4, 8];
pub const PATH_INPUT_ID: &str = "folder-chooser-path";

// Body

pub fn body<'a>(app: &'a Hoplix, chooser: &'a FolderChooser) -> Element<'a, Message> {
    let strings = &app.strings;
    let wrap = |message| Message::FolderChooser(message);
    let up = button(text(ui::file_list::UP_LABEL).center())
        .style(theme::secondary_button)
        .on_press_maybe((!chooser.path.is_empty()).then_some(wrap(ChooserMessage::Up)));
    let up = ui::menu::tip(
        up,
        app.with_shortcut(strings.get("browser.up.tooltip"), &Action::Up),
    );
    let path = text_input(strings.get("browser.path"), &chooser.path_input)
        .id(PATH_INPUT_ID)
        .on_input(move |value| wrap(ChooserMessage::PathEdited(value)))
        .on_submit(wrap(ChooserMessage::PathSubmitted))
        .padding(8)
        .width(Length::Fill);

    let status = match &chooser.state {
        ChooserState::Loading => Some(strings.get("browser.loading").to_string()),
        ChooserState::Failed(error) => Some(ui::error_text(strings, error)),
        ChooserState::Ready if chooser.folders.is_empty() => {
            Some(strings.get("chooser.empty").to_string())
        }
        ChooserState::Ready => None,
    };
    let list: Element<'a, Message> = match status {
        Some(status) => container(text(status).size(13))
            .padding(12)
            .width(Length::Fill)
            .into(),
        None => {
            let mut rows = Column::new().spacing(1).padding(4);
            for name in &chooser.folders {
                rows = rows.push(
                    mouse_area(
                        container(text(format!("▸ {}", shown_name(name))).size(14))
                            .padding(ROW_PADDING)
                            .width(Length::Fill)
                            .style(|theme| theme::row(theme, false, true)),
                    )
                    .on_press(wrap(ChooserMessage::Open(name.clone()))),
                );
            }
            scrollable(rows).height(Length::Fill).into()
        }
    };

    let hint = if chooser.shows_drives() {
        strings.get("chooser.drives")
    } else {
        strings.get("chooser.hint")
    };
    column![
        row![up, path].spacing(8).align_y(Alignment::Center),
        container(list)
            .width(Length::Fill)
            .height(LIST_HEIGHT)
            .style(|theme| theme::pane(theme, false, false)),
        text(hint).size(13),
    ]
    .spacing(10)
    .into()
}
