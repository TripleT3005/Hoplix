use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{self, Tree, Widget};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::widget::{Space, button, container, row, scrollable, text, tooltip};
use iced::{Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::app::{MenuId, MenuMessage, Message};
use crate::theme;

// Constants

const MENU_MAX_WIDTH: f32 = 480.0;
const MENU_MAX_HEIGHT: f32 = 420.0;
const ITEM_PADDING: [u16; 2] = [5, 12];
const ITEM_SIZE: u32 = 13;
const DETAIL_SIZE: u32 = 11;
const DETAIL_SPACING: f32 = 8.0;
const ITEM_SPACING: f32 = 1.0;
const SHORTCUT_SPACING: f32 = 24.0;
const DISABLED_ALPHA: f32 = 0.5;

// Builders

pub fn drop_down<'a>(
    anchor: impl Into<Element<'a, Message>>,
    menu: Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(DropDown {
        anchor: anchor.into(),
        menu,
        on_dismiss: Message::Menu(MenuMessage::Close),
    })
}

pub fn context_area<'a>(
    content: impl Into<Element<'a, Message>>,
    on_open: impl Fn(Point, bool) -> Option<Message> + 'a,
    menu: Option<(Point, Element<'a, Message>)>,
) -> Element<'a, Message> {
    let (position, menu) = match menu {
        Some((position, menu)) => (position, Some(menu)),
        None => (Point::ORIGIN, None),
    };
    Element::new(ContextArea {
        content: content.into(),
        on_open: Box::new(on_open),
        menu,
        position,
        on_dismiss: Message::Menu(MenuMessage::Close),
    })
}

pub fn list<'a>(items: Vec<Element<'a, Message>>) -> Element<'a, Message> {
    container(
        scrollable(Element::new(Items { items })).direction(scrollable::Direction::Vertical(
            scrollable::Scrollbar::new().width(4).scroller_width(4),
        )),
    )
    .padding(4)
    .max_width(MENU_MAX_WIDTH)
    .max_height(MENU_MAX_HEIGHT)
    .style(theme::menu)
    .into()
}

pub fn item<'a>(
    label: impl text::IntoFragment<'a>,
    message: Option<Message>,
) -> Element<'a, Message> {
    button(
        text(label)
            .size(ITEM_SIZE)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .width(Length::Fill)
    .padding(ITEM_PADDING)
    .style(theme::menu_item)
    .on_press_maybe(message.map(|message| Message::Menu(MenuMessage::Choose(Box::new(message)))))
    .into()
}

pub fn detail_item<'a>(
    label: impl text::IntoFragment<'a>,
    detail: impl text::IntoFragment<'a>,
    message: Message,
) -> Element<'a, Message> {
    button(
        row![
            text(label)
                .size(ITEM_SIZE)
                .wrapping(text::Wrapping::WordOrGlyph),
            text(detail)
                .size(DETAIL_SIZE)
                .style(text::secondary)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(DETAIL_SPACING)
        .align_y(iced::Alignment::Center),
    )
    .width(Length::Fill)
    .padding(ITEM_PADDING)
    .style(theme::menu_item)
    .on_press(Message::Menu(MenuMessage::Choose(Box::new(message))))
    .into()
}

pub fn shortcut_item<'a>(
    label: impl text::IntoFragment<'a>,
    shortcut: Option<String>,
    message: Option<Message>,
    highlighted: bool,
) -> Element<'a, Message> {
    let enabled = message.is_some();
    let mut content = row![
        text(label)
            .size(ITEM_SIZE)
            .wrapping(text::Wrapping::WordOrGlyph),
        Space::new().width(Length::Fill),
    ]
    .spacing(SHORTCUT_SPACING)
    .align_y(iced::Alignment::Center);
    if let Some(shortcut) = shortcut {
        content = content.push(
            text(shortcut)
                .size(DETAIL_SIZE)
                .wrapping(text::Wrapping::None)
                .style(move |theme: &Theme| {
                    let mut style = text::secondary(theme);
                    if !enabled {
                        style.color = style.color.map(|color| color.scale_alpha(DISABLED_ALPHA));
                    }
                    style
                }),
        );
    }
    button(content)
        .width(Length::Fill)
        .padding(ITEM_PADDING)
        .style(move |theme, status| {
            let status = match status {
                button::Status::Active if highlighted => button::Status::Hovered,
                status => status,
            };
            theme::menu_item(theme, status)
        })
        .on_press_maybe(
            message.map(|message| Message::Menu(MenuMessage::Choose(Box::new(message)))),
        )
        .into()
}

pub fn heading<'a>(label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    container(text(label).size(ITEM_SIZE).style(text::secondary))
        .padding(ITEM_PADDING)
        .into()
}

pub fn separator<'a>() -> Element<'a, Message> {
    iced::widget::rule::horizontal(1).into()
}

pub fn more_button<'a>(menu: MenuId, label: &'a str, size: u32) -> Element<'a, Message> {
    tip(
        button(text(crate::ui::OVERFLOW_LABEL).size(size))
            .style(theme::text_button)
            .on_press(Message::Menu(MenuMessage::Toggle(menu))),
        label,
    )
}

pub fn tip<'a>(
    content: impl Into<Element<'a, Message>>,
    label: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    tooltip(
        content,
        container(text(label).size(12))
            .padding([4, 8])
            .style(container::bordered_box),
        tooltip::Position::Bottom,
    )
    .into()
}

// Widget

struct DropDown<'a> {
    anchor: Element<'a, Message>,
    menu: Option<Element<'a, Message>>,
    on_dismiss: Message,
}

impl Widget<Message, Theme, Renderer> for DropDown<'_> {
    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.anchor)];
        children.extend(self.menu.as_ref().map(Tree::new));
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.menu {
            Some(menu) => tree.diff_children(&[self.anchor.as_widget(), menu.as_widget()]),
            None => tree.diff_children(&[self.anchor.as_widget()]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.anchor.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.anchor.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.anchor
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.anchor.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.anchor.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.anchor
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let (anchor_tree, rest) = tree.children.split_at_mut(1);
        if let (Some(menu), Some(menu_tree)) = (self.menu.as_mut(), rest.first_mut()) {
            return Some(overlay::Element::new(Box::new(Menu {
                content: menu,
                tree: menu_tree,
                anchor: layout.bounds() + translation,
                on_dismiss: &self.on_dismiss,
            })));
        }
        self.anchor.as_widget_mut().overlay(
            &mut anchor_tree[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

// Context area

struct ContextArea<'a> {
    content: Element<'a, Message>,
    on_open: Box<dyn Fn(Point, bool) -> Option<Message> + 'a>,
    menu: Option<Element<'a, Message>>,
    position: Point,
    on_dismiss: Message,
}

impl Widget<Message, Theme, Renderer> for ContextArea<'_> {
    fn children(&self) -> Vec<Tree> {
        let mut children = vec![Tree::new(&self.content)];
        children.extend(self.menu.as_ref().map(Tree::new));
        children
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.menu {
            Some(menu) => tree.diff_children(&[self.content.as_widget(), menu.as_widget()]),
            None => tree.diff_children(&[self.content.as_widget()]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn size_hint(&self) -> Size<Length> {
        self.content.as_widget().size_hint()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let captured = shell.is_event_captured();
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if let Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right)) = event
            && let Some(position) = cursor.position_over(layout.bounds())
        {
            let on_item = !captured && shell.is_event_captured();
            if let Some(message) = (self.on_open)(position, on_item) {
                shell.publish(message);
                shell.capture_event();
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let (content_tree, rest) = tree.children.split_at_mut(1);
        if let (Some(menu), Some(menu_tree)) = (self.menu.as_mut(), rest.first_mut()) {
            return Some(overlay::Element::new(Box::new(Menu {
                content: menu,
                tree: menu_tree,
                anchor: Rectangle::new(self.position + translation, Size::ZERO),
                on_dismiss: &self.on_dismiss,
            })));
        }
        self.content.as_widget_mut().overlay(
            &mut content_tree[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

// Items

struct Items<'a> {
    items: Vec<Element<'a, Message>>,
}

impl Widget<Message, Theme, Renderer> for Items<'_> {
    fn children(&self) -> Vec<Tree> {
        self.items.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.items);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Shrink, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let max = limits.max();
        let measure = layout::Limits::new(Size::ZERO, max).width(Length::Shrink);
        let width = self
            .items
            .iter_mut()
            .zip(&mut tree.children)
            .map(|(item, tree)| {
                item.as_widget_mut()
                    .layout(tree, renderer, &measure)
                    .size()
                    .width
            })
            .fold(0.0, f32::max)
            .min(max.width);
        let fixed = layout::Limits::new(Size::new(width, 0.0), Size::new(width, max.height));
        let mut height = 0.0;
        let nodes = self
            .items
            .iter_mut()
            .zip(&mut tree.children)
            .enumerate()
            .map(|(index, (item, tree))| {
                if index > 0 {
                    height += ITEM_SPACING;
                }
                let node = item
                    .as_widget_mut()
                    .layout(tree, renderer, &fixed)
                    .move_to(Point::new(0.0, height));
                height += node.size().height;
                node
            })
            .collect();
        layout::Node::with_children(Size::new(width, height), nodes)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        for ((item, tree), layout) in self
            .items
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
        {
            item.as_widget_mut().update(
                tree, event, layout, cursor, renderer, clipboard, shell, viewport,
            );
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((item, tree), layout) in self.items.iter().zip(&tree.children).zip(layout.children()) {
            item.as_widget()
                .draw(tree, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.items
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((item, tree), layout)| {
                item.as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            })
            .max()
            .unwrap_or_default()
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((item, tree), layout) in self
                .items
                .iter_mut()
                .zip(&mut tree.children)
                .zip(layout.children())
            {
                item.as_widget_mut()
                    .operate(tree, layout, renderer, operation);
            }
        });
    }
}

// Overlay

struct Menu<'a, 'b> {
    content: &'a mut Element<'b, Message>,
    tree: &'a mut Tree,
    anchor: Rectangle,
    on_dismiss: &'a Message,
}

impl overlay::Overlay<Message, Theme, Renderer> for Menu<'_, '_> {
    fn layout(&mut self, renderer: &Renderer, bounds: Size) -> layout::Node {
        let below = self.anchor.y + self.anchor.height;
        let space_below = (bounds.height - below).max(0.0);
        let space_above = self.anchor.y.clamp(0.0, bounds.height);
        let natural = self.content.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, bounds),
        );
        let opens_below = natural.size().height <= space_below || space_below >= space_above;
        let height = if opens_below {
            space_below
        } else {
            space_above
        };
        let node = self.content.as_widget_mut().layout(
            self.tree,
            renderer,
            &layout::Limits::new(Size::ZERO, Size::new(bounds.width, height)),
        );
        let size = node.size();
        let x = if self.anchor.x + size.width <= bounds.width {
            self.anchor.x
        } else {
            (self.anchor.x + self.anchor.width - size.width)
                .min(bounds.width - size.width)
                .max(0.0)
        };
        let y = if opens_below {
            below
        } else {
            self.anchor.y - size.height
        };
        node.move_to(Point::new(x, y))
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        self.content.as_widget().draw(
            self.tree,
            renderer,
            theme,
            style,
            layout,
            cursor,
            &layout.bounds(),
        );
    }

    fn operate(
        &mut self,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn widget::Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(self.tree, layout, renderer, operation);
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        if let Event::Mouse(mouse::Event::ButtonPressed(_)) = event
            && !cursor.is_over(layout.bounds())
            && !cursor.is_over(self.anchor)
        {
            shell.publish(self.on_dismiss.clone());
        }
        self.content.as_widget_mut().update(
            self.tree,
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            &layout.bounds(),
        );
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            self.tree,
            layout,
            cursor,
            &layout.bounds(),
            renderer,
        )
    }
}
