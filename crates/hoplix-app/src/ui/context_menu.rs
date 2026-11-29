use iced::{Element, Point};

use crate::app::{Hoplix, Message};
use crate::context_menu::{ContextItem, ContextTarget};
use crate::ui::menu;

// Menu

pub fn menu_for(
    app: &Hoplix,
    shows: impl Fn(ContextTarget) -> bool,
) -> Option<(Point, Element<'_, Message>)> {
    let target = app.context_target().filter(|target| shows(*target))?;
    let highlighted = app.context.highlighted;
    let items: Vec<Element<'_, Message>> = app
        .context_items(target)
        .into_iter()
        .enumerate()
        .map(|(index, item)| match item {
            ContextItem::Entry {
                label,
                shortcut,
                message,
            } => menu::shortcut_item(
                label,
                shortcut,
                message.map(|message| *message),
                highlighted == Some(index),
            ),
            ContextItem::Separator => menu::separator(),
        })
        .collect();
    (!items.is_empty()).then(|| (app.context.position, menu::list(items)))
}
