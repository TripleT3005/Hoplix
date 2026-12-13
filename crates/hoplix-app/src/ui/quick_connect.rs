use hoplix_core::{Site, shown_name};
use iced::widget::{button, row, text};
use iced::{Alignment, Element};

use crate::app::{Hoplix, MenuId, MenuMessage, Message, Page};
use crate::theme;
use crate::ui::menu;

// Constants

pub const ARROW_LABEL: &str = "▾";
const SPLIT_SPACING: f32 = 1.0;
const ARROW_PADDING: [u16; 2] = [5, 8];

// Layout

pub fn split_button(app: &Hoplix) -> Element<'_, Message> {
    let strings = &app.strings;
    let anchor = row![
        button(text(strings.get("sites.open")).wrapping(text::Wrapping::None))
            .style(theme::secondary_button)
            .on_press(Message::ShowPage(Page::Sites)),
        menu::tip(
            button(text(ARROW_LABEL).wrapping(text::Wrapping::None))
                .padding(ARROW_PADDING)
                .style(theme::secondary_button)
                .on_press(Message::Menu(MenuMessage::Toggle(MenuId::Sites))),
            strings.get("sites.menu.tooltip"),
        ),
    ]
    .spacing(SPLIT_SPACING)
    .align_y(Alignment::Center);
    let open = (app.menu == Some(MenuId::Sites)).then(|| {
        let mut items = entries(app);
        if items.is_empty() {
            items.push(menu::heading(strings.get("sites.menu.empty")));
        }
        items.push(menu::separator());
        items.push(menu::item(
            strings.get("sites.menu.manage"),
            Some(Message::ShowPage(Page::Sites)),
        ));
        menu::list(items)
    });
    menu::drop_down(anchor, open)
}

pub fn split_button_width(app: &Hoplix) -> f32 {
    crate::ui::button_width(app.strings.get("sites.open"))
        + SPLIT_SPACING
        + crate::ui::button_width(ARROW_LABEL)
}

pub fn overflow_entries(app: &Hoplix) -> Vec<Element<'_, Message>> {
    let sites = entries(app);
    if sites.is_empty() {
        return sites;
    }
    let mut items = vec![
        menu::separator(),
        menu::heading(app.strings.get("sites.menu.connect_to")),
    ];
    items.extend(sites);
    items
}

fn entries(app: &Hoplix) -> Vec<Element<'_, Message>> {
    let mut items = Vec::new();
    let mut group: Option<&str> = None;
    for site in app.sites.sorted() {
        if group != Some(site.folder.as_str()) {
            group = Some(site.folder.as_str());
            if !site.folder.is_empty() {
                if !items.is_empty() {
                    items.push(menu::separator());
                }
                items.push(menu::heading(shown_name(&site.folder)));
            }
        }
        items.push(entry(site));
    }
    items
}

fn entry(site: &Site) -> Element<'_, Message> {
    menu::detail_item(
        shown_name(&site.name),
        format!("{}://{}", site.protocol.scheme(), shown_name(&site.host)),
        Message::SiteConnect(site.id.clone()),
    )
}
