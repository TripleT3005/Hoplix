use hoplix_core::{SearchHit, permission_text, shown_name};
use iced::widget::{
    Column, Row, Space, button, checkbox, column, container, mouse_area, row, rule, scrollable,
    text, text_input,
};
use iced::{Alignment, Element, Length, Point};

use crate::app::{Hoplix, MenuId, MenuMessage, Message, Tab, TabId, TabMessage};
use crate::commands::Action;
use crate::context_menu::{ContextMessage, ContextTarget};
use crate::file_list::{BookmarkChoice, BookmarksDialog, ListMessage};
use crate::i18n::Strings;
use crate::properties::{Loaded, PropertiesDialog, PropertiesMessage, SizeState};
use crate::search::{SearchDialog, SearchMessage, SearchResults};
use crate::ui::menu;
use crate::ui::rows::{self, ROW_PADDING, SCROLLBAR_GAP};
use crate::{format, local_time, theme, ui};

// Constants

pub const UP_LABEL: &str = "↑";
pub const REFRESH_LABEL: &str = "↻";
pub(super) const ARROW_WIDTH: f32 = 14.0;
const RESULT_SIZE_WIDTH: f32 = 90.0;
const RESULT_MODIFIED_WIDTH: f32 = 130.0;
const LABEL_WIDTH: f32 = 120.0;
const PERMISSION_COLUMN: f32 = 80.0;
const BOOKMARK_LIST_HEIGHT: f32 = 320.0;
const PERMISSION_BITS: [(&str, [u32; 3]); 3] = [
    ("properties.owner_access", [0o400, 0o200, 0o100]),
    ("properties.group_access", [0o040, 0o020, 0o010]),
    ("properties.other_access", [0o004, 0o002, 0o001]),
];

// Toolbar

pub fn history_buttons<'a>(app: &'a Hoplix, tab: &'a Tab) -> [Element<'a, Message>; 3] {
    let strings = &app.strings;
    let id = tab.id;
    let back = button(text("←").width(Length::Fixed(ARROW_WIDTH)).center())
        .style(theme::secondary_button)
        .on_press_maybe(
            (!tab.list.back.is_empty()).then_some(Message::List(ListMessage::Back(id))),
        );
    let forward = button(text("→").width(Length::Fixed(ARROW_WIDTH)).center())
        .style(theme::secondary_button)
        .on_press_maybe(
            (!tab.list.forward.is_empty()).then_some(Message::List(ListMessage::Forward(id))),
        );
    let up = button(text(UP_LABEL).width(Length::Fixed(ARROW_WIDTH)).center())
        .style(theme::secondary_button)
        .on_press_maybe(
            tab.file_system
                .parent(&tab.path)
                .map(|_| Message::Tab(id, TabMessage::Up)),
        );
    [
        menu::tip(
            back,
            app.with_shortcut(strings.get("browser.back.tooltip"), &Action::Back),
        ),
        menu::tip(
            forward,
            app.with_shortcut(strings.get("browser.forward.tooltip"), &Action::Forward),
        ),
        menu::tip(
            up,
            app.with_shortcut(strings.get("browser.up.tooltip"), &Action::Up),
        ),
    ]
}

pub fn refresh_button<'a>(app: &'a Hoplix, tab: &'a Tab) -> Element<'a, Message> {
    let refresh = button(
        text(REFRESH_LABEL)
            .width(Length::Fixed(ARROW_WIDTH))
            .center(),
    )
    .style(theme::secondary_button)
    .on_press_maybe((!tab.path.is_empty()).then_some(Message::Tab(tab.id, TabMessage::Refresh)));
    menu::tip(
        refresh,
        app.with_shortcut(app.strings.get("browser.refresh"), &Action::Refresh),
    )
}

pub fn bookmark_menu<'a>(app: &'a Hoplix, tab: &'a Tab) -> Option<Element<'a, Message>> {
    let strings = &app.strings;
    let bookmarks = app.tab_bookmarks(tab)?;
    let id = tab.id;
    let menu_id = MenuId::Bookmarks(id);
    let marker = if bookmarks.contains(&tab.path) {
        "★"
    } else {
        "☆"
    };
    let anchor = menu::tip(
        button(text(marker).width(Length::Fixed(ARROW_WIDTH)).center())
            .style(theme::secondary_button)
            .on_press(Message::Menu(MenuMessage::Toggle(menu_id))),
        app.with_shortcut(strings.get("bookmarks.tooltip"), &Action::AddBookmark),
    );
    let open = (app.menu == Some(menu_id)).then(|| {
        let choose = |choice| Some(Message::List(ListMessage::Bookmark(id, choice)));
        let mut items: Vec<Element<'a, Message>> = bookmarks
            .items
            .iter()
            .map(|bookmark| {
                menu::item(
                    shown_name(&bookmark.name),
                    choose(BookmarkChoice::Open(bookmark.path.clone())),
                )
            })
            .collect();
        if !items.is_empty() {
            items.push(rule::horizontal(1).into());
        }
        if !tab.path.is_empty() && !bookmarks.contains(&tab.path) {
            items.push(menu::item(
                strings.get("bookmarks.add"),
                choose(BookmarkChoice::Add),
            ));
        }
        items.push(menu::item(
            strings.get("bookmarks.edit"),
            choose(BookmarkChoice::Edit),
        ));
        menu::list(items)
    });
    Some(menu::drop_down(anchor, open))
}

pub fn filter_row<'a>(app: &'a Hoplix, tab: &'a Tab) -> Element<'a, Message> {
    let strings = &app.strings;
    let id = tab.id;
    let placeholder = app.text_with_shortcut("filter.placeholder", &Action::Filter);
    let mut filter = row![
        text_input(&placeholder, &tab.list.filter)
            .id(ui::filter_input_id(id))
            .on_input(move |value| Message::List(ListMessage::Filter(id, value)))
            .size(13)
            .padding(5),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    if !tab.list.filter.is_empty() {
        filter = filter.push(
            button(text("×").size(13))
                .padding([2, 8])
                .style(theme::text_button)
                .on_press(Message::List(ListMessage::ClearFilter(id))),
        );
    }
    filter
        .push(
            button(text(strings.get("search.open")).size(13))
                .style(theme::text_button)
                .on_press_maybe(
                    (!tab.path.is_empty()).then_some(Message::Search(SearchMessage::Open)),
                ),
        )
        .into()
}

// Search results

pub fn results_view<'a>(
    strings: &'a Strings,
    tab: &'a Tab,
    results: &'a SearchResults,
    show_modified: bool,
    menu: Option<(Point, Element<'a, Message>)>,
) -> Element<'a, Message> {
    let id = tab.id;
    let count = results.hits.len().to_string();
    let summary = if results.running {
        strings.format(
            "search.running",
            &[("pattern", &results.pattern), ("count", &count)],
        )
    } else {
        strings.format(
            "search.done",
            &[("pattern", &results.pattern), ("count", &count)],
        )
    };
    let mut bar = row![
        text(summary)
            .size(13)
            .width(Length::Fill)
            .wrapping(text::Wrapping::WordOrGlyph)
    ]
    .spacing(6)
    .align_y(Alignment::Center);
    if results.running {
        bar = bar.push(
            button(text(strings.get("search.cancel")).size(13))
                .style(theme::secondary_button)
                .on_press(Message::Search(SearchMessage::Cancel(id))),
        );
    }
    bar = bar.push(
        button(text(strings.get("search.close")).size(13))
            .style(theme::secondary_button)
            .on_press(Message::Search(SearchMessage::Close(id))),
    );
    let mut view = column![bar].spacing(6);
    if results.unreadable > 0 {
        view = view.push(
            text(strings.format(
                "search.unreadable",
                &[("count", &results.unreadable.to_string())],
            ))
            .size(12),
        );
    }
    if results.truncated {
        view = view.push(
            text(strings.format(
                "search.truncated",
                &[("count", &crate::search::MAX_RESULTS.to_string())],
            ))
            .size(12),
        );
    }
    if results.hits.is_empty() {
        let message = if results.running {
            strings.get("browser.loading")
        } else {
            strings.get("search.nothing")
        };
        return view
            .push(container(text(message)).center(Length::Fill))
            .into();
    }
    let mut header = row![
        text(strings.get("browser.name"))
            .size(13)
            .width(Length::FillPortion(2))
            .wrapping(text::Wrapping::None),
        text(strings.get("search.folder"))
            .size(13)
            .width(Length::FillPortion(3))
            .wrapping(text::Wrapping::None),
        text(strings.get("browser.size"))
            .size(13)
            .width(RESULT_SIZE_WIDTH)
            .align_x(Alignment::End)
            .wrapping(text::Wrapping::None),
    ];
    if show_modified {
        header = header.push(Space::new().width(16)).push(
            text(strings.get("browser.modified"))
                .size(13)
                .width(RESULT_MODIFIED_WIDTH)
                .wrapping(text::Wrapping::None),
        );
    }
    let header = header
        .push(Space::new().width(SCROLLBAR_GAP))
        .padding([0, ROW_PADDING[1]]);
    let marker = if tab.file_system.is_remote() {
        '/'
    } else {
        std::path::MAIN_SEPARATOR
    };
    let content = rows::windowed(results.hits.len(), results.viewport.as_ref(), |index| {
        let hit = &results.hits[index];
        result_row(strings, id, results, (index, hit), marker, show_modified)
    })
    .padding(iced::Padding::ZERO.right(SCROLLBAR_GAP));
    let list = scrollable(content)
        .id(ui::results_list_id(id))
        .on_scroll(move |viewport| Message::Search(SearchMessage::Scrolled(id, viewport)))
        .height(Length::Fill);
    let list = menu::context_area(
        list,
        move |position, on_hit| {
            on_hit.then_some(Message::ContextMenu(ContextMessage::Open(
                ContextTarget::Result(id),
                position,
            )))
        },
        menu,
    );
    view.push(header).push(list).into()
}

fn result_row<'a>(
    strings: &'a Strings,
    id: TabId,
    results: &'a SearchResults,
    (index, hit): (usize, &'a SearchHit),
    marker: char,
    show_modified: bool,
) -> Element<'a, Message> {
    let selected = results.selected == Some(index);
    let name = shown_name(&hit.entry.name);
    let name = if hit.entry.is_directory() {
        format!("{name}{marker}")
    } else {
        name.into_owned()
    };
    let folder = shown_name(&relative_folder(&results.root, &hit.directory)).into_owned();
    let size = hit
        .entry
        .size
        .map(|bytes| format::size(bytes, strings.get("number.decimal_separator")))
        .unwrap_or_default();
    let modified = hit
        .entry
        .modified
        .and_then(local_time::local)
        .map(|time| local_time::format(&time, strings.get("date.format")))
        .unwrap_or_default();
    let mut content = row![
        container(text(name).size(14).wrapping(text::Wrapping::None))
            .width(Length::FillPortion(2))
            .clip(true),
        container(
            text(if folder.is_empty() {
                strings.get("search.here").to_string()
            } else {
                folder
            })
            .size(13)
            .wrapping(text::Wrapping::None)
        )
        .width(Length::FillPortion(3))
        .clip(true),
        text(size)
            .size(13)
            .width(RESULT_SIZE_WIDTH)
            .align_x(Alignment::End)
            .wrapping(text::Wrapping::None),
    ]
    .align_y(Alignment::Center);
    if show_modified {
        content = content.push(Space::new().width(16)).push(
            text(modified)
                .size(13)
                .width(RESULT_MODIFIED_WIDTH)
                .wrapping(text::Wrapping::None),
        );
    }
    let even = index.is_multiple_of(2);
    mouse_area(rows::row_box(content).style(move |theme| theme::row(theme, selected, even)))
        .on_press(Message::Search(SearchMessage::Select(id, index)))
        .on_right_press(Message::ContextMenu(ContextMessage::ResultRow(id, index)))
        .on_double_click(Message::Search(SearchMessage::Reveal(id, index)))
        .into()
}

fn relative_folder(root: &str, directory: &str) -> String {
    directory
        .strip_prefix(root)
        .unwrap_or(directory)
        .trim_start_matches(['/', '\\'])
        .to_string()
}

// Search dialog

pub fn search_body<'a>(app: &'a Hoplix, dialog: &'a SearchDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    let path = app
        .tab_by_id(dialog.tab)
        .map(|tab| tab.path.as_str())
        .unwrap_or_default();
    let submit = dialog.can_start().then_some(Message::DialogConfirmed);
    let mut body = column![
        text(strings.format("search.text", &[("path", &shown_name(path))]))
            .wrapping(text::Wrapping::WordOrGlyph),
        text_input(strings.get("search.pattern"), &dialog.pattern)
            .id(ui::dialog_input_id())
            .on_input(|value| Message::Search(SearchMessage::Pattern(value)))
            .on_submit_maybe(submit.clone())
            .padding(8),
        text(strings.get("search.pattern_hint")).size(12),
        row![
            text(strings.get("search.depth")).width(Length::Fill),
            text_input(strings.get("search.depth_unlimited"), &dialog.depth)
                .on_input(|value| Message::Search(SearchMessage::Depth(value)))
                .on_submit_maybe(submit)
                .width(140)
                .padding(6),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);
    if !dialog.can_start() {
        body = body.push(text(strings.get("search.depth_invalid")).size(13));
    }
    body.into()
}

// Bookmarks dialog

pub fn bookmarks_body<'a>(app: &'a Hoplix, dialog: &'a BookmarksDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    if dialog.items.is_empty() {
        return text(app.text_with_shortcut("bookmarks.none", &Action::AddBookmark)).into();
    }
    let items = dialog.items.iter().enumerate().map(|(index, bookmark)| {
        column![
            row![
                text_input(strings.get("operation.name"), &bookmark.name)
                    .on_input(move |name| Message::List(ListMessage::BookmarkRenamed(index, name)))
                    .padding(6),
                button(text(strings.get("bookmarks.remove")).size(13))
                    .style(theme::secondary_button)
                    .on_press(Message::List(ListMessage::BookmarkRemoved(index))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            text(shown_name(&bookmark.path))
                .size(12)
                .wrapping(text::Wrapping::WordOrGlyph),
        ]
        .spacing(2)
        .into()
    });
    container(scrollable(
        Column::with_children(items)
            .spacing(10)
            .padding(iced::Padding::ZERO.right(12)),
    ))
    .max_height(BOOKMARK_LIST_HEIGHT)
    .into()
}

// Properties dialog

pub fn properties_body<'a>(app: &'a Hoplix, dialog: &'a PropertiesDialog) -> Element<'a, Message> {
    let strings = &app.strings;
    let properties = match &dialog.loaded {
        Loaded::Loading => return text(strings.get("browser.loading")).into(),
        Loaded::Failed(error) => return ui::notice(ui::error_text(strings, error)),
        Loaded::Ready(properties) => properties,
    };
    let entry = &properties.entry;
    let kind = match (entry.is_directory(), entry.is_link) {
        (true, false) => strings.get("browser.kind.folder"),
        (false, false) => strings.get("browser.kind.file"),
        (true, true) => strings.get("properties.folder_link"),
        (false, true) => strings.get("properties.file_link"),
    };
    let separator = strings.get("number.decimal_separator");
    let mut body = column![
        field(
            strings.get("operation.name"),
            text(shown_name(&dialog.name)).into()
        ),
        field(
            strings.get("browser.path"),
            text(shown_name(&dialog.path))
                .size(13)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        ),
        field(strings.get("browser.kind"), text(kind).into()),
    ]
    .spacing(8);
    let size: Element<'a, Message> = if entry.is_directory() {
        folder_size(strings, dialog.size)
    } else {
        text(
            entry
                .size
                .map(|bytes| {
                    strings.format(
                        "properties.bytes",
                        &[
                            ("size", &format::size(bytes, separator)),
                            ("bytes", &bytes.to_string()),
                        ],
                    )
                })
                .unwrap_or_default(),
        )
        .into()
    };
    body = body.push(field(strings.get("browser.size"), size));
    if let Some(modified) = entry
        .modified
        .and_then(local_time::local)
        .map(|time| local_time::format(&time, strings.get("date.format")))
    {
        body = body.push(field(
            strings.get("browser.modified"),
            text(modified).into(),
        ));
    }
    if let Some(owner) = &properties.owner {
        body = body.push(field(
            strings.get("properties.owner"),
            text(shown_name(owner)).into(),
        ));
    }
    if let Some(group) = &properties.group {
        body = body.push(field(
            strings.get("properties.group"),
            text(shown_name(group)).into(),
        ));
    }
    if let Some(attributes) = properties.attributes {
        let yes_no = |value: bool| {
            strings.get(if value {
                "properties.yes"
            } else {
                "properties.no"
            })
        };
        body = body
            .push(field(
                strings.get("properties.read_only"),
                text(yes_no(attributes.read_only)).into(),
            ))
            .push(field(
                strings.get("properties.hidden"),
                text(yes_no(attributes.hidden)).into(),
            ));
    }
    if dialog.shows_permissions() {
        body = body.push(permissions(strings, dialog, properties.permissions));
    }
    if dialog.applying {
        body = body.push(text(strings.get("properties.applying")).size(13));
    }
    if let Some(error) = &dialog.error {
        body = body.push(ui::notice(ui::error_text(strings, error)));
    }
    body.into()
}

pub fn properties_confirm(dialog: &PropertiesDialog) -> &'static str {
    if dialog.can_change && dialog.shows_permissions() {
        "properties.apply"
    } else {
        "properties.close"
    }
}

fn field<'a>(label: &'a str, value: Element<'a, Message>) -> Element<'a, Message> {
    row![text(label).size(13).width(LABEL_WIDTH), value]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

fn folder_size<'a>(strings: &'a Strings, size: SizeState) -> Element<'a, Message> {
    match size {
        SizeState::Idle => button(text(strings.get("properties.count")).size(13))
            .style(theme::secondary_button)
            .on_press(Message::Properties(PropertiesMessage::CountSize))
            .into(),
        SizeState::Counting => row![
            text(strings.get("properties.counting")).size(13),
            button(text(strings.get("search.cancel")).size(13))
                .style(theme::secondary_button)
                .on_press(Message::Properties(PropertiesMessage::CancelSize)),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into(),
        SizeState::Done(size) => {
            let separator = strings.get("number.decimal_separator");
            let mut summary = strings.format(
                "properties.folder_size",
                &[
                    ("size", &format::size(size.bytes, separator)),
                    ("files", &size.files.to_string()),
                    ("folders", &size.folders.to_string()),
                ],
            );
            if size.unreadable > 0 {
                summary.push(' ');
                summary.push_str(&strings.format(
                    "properties.unreadable",
                    &[("count", &size.unreadable.to_string())],
                ));
            }
            text(summary)
                .size(13)
                .wrapping(text::Wrapping::WordOrGlyph)
                .into()
        }
    }
}

fn permissions<'a>(
    strings: &'a Strings,
    dialog: &'a PropertiesDialog,
    original: Option<u32>,
) -> Element<'a, Message> {
    let mode = dialog.edited_mode().or(original);
    let editable = dialog.can_change && !dialog.applying;
    let letters = mode.map(permission_text).unwrap_or_default();
    let mut octal = text_input("755", &dialog.mode).width(80).padding(6);
    if editable {
        octal = octal.on_input(|value| Message::Properties(PropertiesMessage::Mode(value)));
    }
    let mut grid = column![
        row![
            Space::new().width(LABEL_WIDTH),
            text(strings.get("properties.read"))
                .size(12)
                .width(PERMISSION_COLUMN),
            text(strings.get("properties.write"))
                .size(12)
                .width(PERMISSION_COLUMN),
            text(strings.get("properties.execute"))
                .size(12)
                .width(PERMISSION_COLUMN),
        ]
        .spacing(8)
    ]
    .spacing(4);
    for (label, bits) in PERMISSION_BITS {
        let mut line = Row::new()
            .push(text(strings.get(label)).size(13).width(LABEL_WIDTH))
            .spacing(8)
            .align_y(Alignment::Center);
        for bit in bits {
            let checked = mode.is_some_and(|mode| mode & bit != 0);
            let mut cell = checkbox(checked).size(16);
            if editable {
                cell =
                    cell.on_toggle(move |on| Message::Properties(PropertiesMessage::Bit(bit, on)));
            }
            line = line.push(container(cell).width(PERMISSION_COLUMN));
        }
        grid = grid.push(line);
    }
    let mut section = column![
        field(
            strings.get("properties.permissions"),
            row![octal, text(letters).font(iced::Font::MONOSPACE)]
                .spacing(10)
                .align_y(Alignment::Center)
                .into()
        ),
        grid,
    ]
    .spacing(8);
    if dialog.edited_mode().is_none() && editable {
        section = section.push(text(strings.get("properties.invalid_mode")).size(13));
    }
    if !dialog.can_change {
        section = section.push(text(strings.get("properties.read_only_server")).size(13));
    } else if dialog.is_directory() {
        let mut recursive = column![
            checkbox(dialog.recursive)
                .label(strings.get("properties.recursive"))
                .on_toggle_maybe(editable.then_some(|value| {
                    Message::Properties(PropertiesMessage::Recursive(value))
                })),
        ]
        .spacing(6);
        if dialog.recursive {
            recursive = recursive.push(
                row![
                    Space::new().width(24),
                    checkbox(dialog.files)
                        .label(strings.get("properties.apply_files"))
                        .on_toggle_maybe(editable.then_some(|value| {
                            Message::Properties(PropertiesMessage::Files(value))
                        })),
                    checkbox(dialog.folders)
                        .label(strings.get("properties.apply_folders"))
                        .on_toggle_maybe(editable.then_some(|value| {
                            Message::Properties(PropertiesMessage::Folders(value))
                        })),
                ]
                .spacing(16),
            );
        }
        section = section.push(recursive);
    }
    section.into()
}
