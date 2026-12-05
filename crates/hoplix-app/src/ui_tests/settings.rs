use iced::keyboard::key::Named;
use iced::theme::Mode;

use hoplix_core::{RetryPolicy, SpeedLimits};

use super::*;
use crate::app::Page;
use crate::settings::{RateUnit, SpeedLimit, ThemePreference};
use crate::settings_navigation::Section;

// Helpers

fn settings_page(name: &str) -> Harness {
    let mut harness = Harness::new(name);
    harness.click("Settings");
    assert_eq!(harness.app.page, Page::Settings);
    harness
}

fn saved(harness: &Harness) -> Settings {
    Settings::load(Some(&harness.root.config()))
}

fn is_dark(harness: &Harness) -> bool {
    harness.app.theme().extended_palette().is_dark
}

// Unreadable file

#[test]
fn an_unreadable_settings_file_is_not_overwritten() {
    let mut harness = Harness::start("settings-unreadable", Layout::Modern, |root| {
        let file = root.config().join(crate::settings::FILE_NAME);
        fs::remove_file(&file).expect("removing failed");
        fs::create_dir(&file).expect("creating failed");
    });
    assert!(harness.app.is_unreadable(crate::settings::FILE_NAME));
    assert!(harness.app.notice.is_some());

    harness.app.settings.editor = "changed".to_string();
    harness.app.save_settings();
    assert!(
        harness
            .root
            .config()
            .join(crate::settings::FILE_NAME)
            .is_dir()
    );
    assert!(harness.app.notice.is_some());
}

// Theme

#[test]
fn the_theme_switches_at_runtime() {
    let mut harness = settings_page("theme");
    harness.pick("Appearance", 2);
    assert_eq!(harness.app.settings.theme, ThemePreference::Dark);
    assert!(is_dark(&harness));
    assert_eq!(saved(&harness).theme, ThemePreference::Dark);
    harness.pick("Appearance", 1);
    assert_eq!(harness.app.settings.theme, ThemePreference::Light);
    assert!(!is_dark(&harness));

    harness.pick("Appearance", 0);
    assert_eq!(harness.app.settings.theme, ThemePreference::System);
    assert_eq!(saved(&harness).theme, ThemePreference::System);
    if crate::theme::mode_override().is_none() {
        harness.send(Message::SystemThemeChanged(Mode::Dark));
        assert!(is_dark(&harness));
        harness.send(Message::SystemThemeChanged(Mode::Light));
        assert!(!is_dark(&harness));
    }
}

#[test]
fn theme_changes_update_the_title_bar() {
    let mut harness = Harness::new("title-bar");
    let task = harness
        .app
        .update(Message::ThemeSelected(ThemePreference::Dark));
    let first = task::into_stream(task)
        .and_then(|mut stream| iced_test::futures::futures::executor::block_on(stream.next()));
    if cfg!(windows) {
        assert!(matches!(first, Some(Action::Window(_))));
    } else {
        assert!(first.is_none());
    }
    let task = harness
        .app
        .update(Message::ThemeSelected(ThemePreference::Light));
    assert_eq!(task::into_stream(task).is_some(), cfg!(windows));

    let task = harness
        .app
        .update(Message::RunAction(crate::commands::Action::ToggleTheme));
    assert!(is_dark(&harness));
    let first = task::into_stream(task)
        .and_then(|mut stream| iced_test::futures::futures::executor::block_on(stream.next()));
    assert_eq!(matches!(first, Some(Action::Window(_))), cfg!(windows));
}

// Language

#[test]
fn the_language_switches_at_runtime() {
    let mut harness = settings_page("language");
    harness.pick("Language", 1);
    assert_eq!(harness.app.settings.language.as_deref(), Some("de"));
    assert!(harness.has("Einstellungen"));
    assert!(harness.has("Zurück"));
    assert_eq!(saved(&harness).language.as_deref(), Some("de"));
    harness.pick("Sprache", 2);
    assert_eq!(harness.app.settings.language.as_deref(), Some("en"));
    assert!(harness.has("Settings"));
    assert!(harness.has("Back"));
}

// Layout and transfers

#[test]
fn layout_and_parallel_transfers_are_saved() {
    let mut harness = settings_page("layout");
    harness.pick("Layout", 1);
    assert_eq!(harness.app.panes.len(), 2);
    assert_eq!(saved(&harness).layout, Layout::Classic);
    harness.pick("Parallel transfers", 3);
    assert_eq!(harness.app.settings.parallel_transfers, 4);
    assert_eq!(saved(&harness).parallel_transfers, 4);

    harness.key(Named::Escape);
    assert_eq!(harness.app.page, Page::Browser);
    assert!(harness.has("Copy to other side →"));
    harness.click("Settings");
    harness.pick("Layout", 0);
    assert_eq!(harness.app.panes.len(), 1);
    assert_eq!(harness.app.panes[0].tabs.len(), 2);
    harness.click("Back");
    assert_eq!(harness.app.page, Page::Browser);
}

#[test]
fn the_palette_toggles_theme_and_layout() {
    let mut harness = Harness::new("toggles");
    let dark = is_dark(&harness);
    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("light and dark");
    harness.key(Named::Enter);
    assert_ne!(is_dark(&harness), dark);
    harness.shortcut("k", Modifiers::CTRL);
    harness.type_text("classic layout");
    harness.key(Named::Enter);
    assert_eq!(harness.app.settings.layout, Layout::Classic);
    assert_eq!(harness.app.panes.len(), 2);
    assert_eq!(saved(&harness).layout, Layout::Classic);
}

// Sections

const UNIT_OFFSET: f32 = 160.0 + 12.0 + 140.0 + 8.0 + 24.0;

#[test]
fn settings_are_grouped_in_sections_in_both_languages() {
    let mut harness = settings_page("sections");
    for title in [
        "General",
        "Transfers",
        "Connections",
        "Passwords",
        "Editing",
        "Upload changes automatically",
    ] {
        assert!(harness.has(title), "{title}");
    }
    harness.scroll_settings(0.0);
    harness.pick("Language", 1);
    for title in [
        "Allgemein",
        "Übertragungen",
        "Gleichzeitige Downloads",
        "Download-Limit",
        "Verbindungen",
        "Abgebrochene SFTP-Sitzungen automatisch neu verbinden",
        "Passwörter",
        "Bearbeiten",
    ] {
        assert!(harness.has(title), "{title}");
    }
}

// Transfer settings

#[test]
fn transfer_limits_update_the_queue_and_persist() {
    let mut harness = settings_page("transfer-limits");
    harness.pick("Parallel downloads", 2);
    harness.pick("Parallel uploads", 1);
    assert_eq!(harness.app.settings.parallel_downloads, Some(2));
    assert_eq!(harness.app.settings.parallel_uploads, Some(1));
    let parallelism = harness.app.transfers.parallelism();
    assert_eq!(
        (parallelism.downloads, parallelism.uploads),
        (Some(2), Some(1))
    );
    assert_eq!(parallelism.download_limit(), 2);
    assert_eq!(parallelism.upload_limit(), 1);

    harness.pick("Parallel downloads", 0);
    assert_eq!(harness.app.transfers.parallelism().downloads, None);
    assert_eq!(saved(&harness).parallel_downloads, None);
    assert_eq!(saved(&harness).parallel_uploads, Some(1));

    harness.fill("Download limit", "2");
    assert_eq!(
        harness.app.transfers.speed_limits().download,
        Some(2 * 1024 * 1024)
    );
    let row = harness.bounds("Download limit");
    harness.pick_at(
        Point::new(row.x + UNIT_OFFSET, row.center_y()),
        0,
        2,
        FONT_SIZE,
    );
    assert_eq!(harness.app.settings.download_limit.unit, RateUnit::KiB);
    assert_eq!(
        harness.app.transfers.speed_limits().download,
        Some(2 * 1024)
    );

    harness.fill("Upload limit", "12x");
    assert_eq!(harness.app.settings.upload_limit.amount, 12);
    harness.fill("Upload limit", "0");
    assert_eq!(harness.app.transfers.speed_limits().upload, None);
    harness.fill("Upload limit", "750");
    assert_eq!(
        harness.app.transfers.speed_limits(),
        SpeedLimits {
            download: Some(2 * 1024),
            upload: Some(750 * 1024 * 1024),
        }
    );
    assert_eq!(saved(&harness).upload_limit.amount, 0);
    harness.key(Named::Enter);
    assert_eq!(
        saved(&harness).download_limit,
        SpeedLimit {
            amount: 2,
            unit: RateUnit::KiB,
        }
    );
    assert_eq!(saved(&harness).upload_limit.amount, 750);

    harness.fill("Upload limit", "");
    assert_eq!(harness.app.transfers.speed_limits().upload, None);
    assert_eq!(saved(&harness).upload_limit.amount, 750);
    harness.send(Message::ShowPage(Page::Browser));
    assert_eq!(saved(&harness).upload_limit.amount, 0);
}

#[test]
fn retry_settings_update_the_queue_and_persist() {
    let mut harness = settings_page("retry-settings");
    assert!(harness.has("First retry after"));
    harness.pick("Retries", 0);
    assert_eq!(harness.app.settings.retry_attempts, 0);
    harness.pick("Retries", 7);
    harness.pick("First retry after", 4);
    assert_eq!(
        harness.app.transfers.retry_policy(),
        RetryPolicy {
            attempts: 7,
            delay: Duration::from_secs(5),
        }
    );

    assert!(harness.app.settings.auto_reconnect);
    harness.click("Reconnect dropped SFTP sessions automatically");
    assert!(!harness.app.settings.auto_reconnect);
    let stored = saved(&harness);
    assert_eq!((stored.retry_attempts, stored.retry_delay), (7, 5));
    assert!(!stored.auto_reconnect);
    assert_eq!(stored, harness.app.settings);
    harness.click("Reconnect dropped SFTP sessions automatically");
    assert!(saved(&harness).auto_reconnect);
}

#[test]
fn saved_transfer_settings_apply_at_start() {
    let harness = Harness::start("transfer-start", Layout::Modern, |root| {
        Settings {
            language: Some("en".to_string()),
            parallel_transfers: 5,
            parallel_downloads: Some(3),
            parallel_uploads: None,
            download_limit: SpeedLimit {
                amount: 300,
                unit: RateUnit::KiB,
            },
            retry_attempts: 9,
            retry_delay: 20,
            ..Settings::default()
        }
        .save(&root.config())
        .expect("saving the test settings failed");
    });
    let queue = &harness.app.transfers;
    assert_eq!(queue.parallelism().total, 5);
    assert_eq!(queue.parallelism().download_limit(), 3);
    assert_eq!(queue.parallelism().upload_limit(), 5);
    assert_eq!(queue.speed_limits().download, Some(300 * 1024));
    assert_eq!(queue.speed_limits().upload, None);
    assert_eq!(
        queue.retry_policy(),
        RetryPolicy {
            attempts: 9,
            delay: Duration::from_secs(20),
        }
    );
}

// Navigation

const HEADING_TOP: f32 = 24.0;
const NARROW: Size = Size::new(760.0, 560.0);
const SHORT: Size = Size::new(1280.0, 700.0);

#[derive(Clone)]
struct PageScroll {
    viewport: Rectangle,
    offset: f32,
    max: f32,
}

fn page_scroll(harness: &mut Harness) -> PageScroll {
    let wanted = widget::Id::new(SETTINGS_SCROLL_ID);
    harness
        .search(
            move |candidate: Candidate<'_>| match candidate {
                Candidate::Scrollable {
                    id: Some(id),
                    bounds,
                    content_bounds,
                    translation,
                    ..
                } if *id == wanted => Some(PageScroll {
                    viewport: bounds,
                    offset: translation.y,
                    max: (content_bounds.height - bounds.height).max(0.0),
                }),
                _ => None,
            },
            false,
        )
        .pop()
        .expect("the settings page is not scrollable")
}

fn heading(harness: &mut Harness, title: &str) -> Option<Rectangle> {
    let left = page_scroll(harness).viewport.x;
    harness
        .find_all(title)
        .into_iter()
        .find(|bounds| bounds.x >= left)
}

fn wheel(harness: &mut Harness, pixels: f32) {
    let viewport = page_scroll(harness).viewport;
    harness.move_to(viewport.center());
    harness.event(Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -pixels },
    }));
}

fn assert_heading_on_top(harness: &mut Harness, title: &str) {
    let scroll = page_scroll(harness);
    let heading = heading(harness, title).unwrap_or_else(|| panic!("{title} is not visible"));
    let top = heading.y - scroll.viewport.y;
    let at_bottom = scroll.offset >= scroll.max - 1.0;
    assert!(
        (top - HEADING_TOP).abs() <= 1.5 || (at_bottom && top >= 0.0),
        "{title} is {top} px below the top at offset {} of {}",
        scroll.offset,
        scroll.max
    );
}

#[test]
fn the_navigation_jumps_to_every_section() {
    let mut harness = settings_page("navigation");
    harness.resize(SHORT);
    assert_eq!(harness.app.settings_navigation.active, Section::General);
    let sections = [
        ("Transfers", Section::Transfers),
        ("Connections", Section::Connections),
        ("Passwords", Section::Passwords),
        ("Editing", Section::Editor),
        ("Preview", Section::Preview),
        ("Updates", Section::Updates),
    ];
    for (title, section) in sections {
        harness.click(title);
        harness.redraw();
        assert_eq!(harness.app.settings_navigation.active, section, "{title}");
        assert_heading_on_top(&mut harness, title);
    }
    for (title, _) in &sections[..3] {
        harness.click(title);
        let scroll = page_scroll(&mut harness);
        let heading = heading(&mut harness, title).expect("the heading is not visible");
        assert!(
            (heading.y - scroll.viewport.y - HEADING_TOP).abs() <= 1.5,
            "{title} {heading:?} {:?} {} {}",
            scroll.viewport,
            scroll.offset,
            scroll.max
        );
        assert!(scroll.offset < scroll.max);
    }

    harness.click("General");
    harness.redraw();
    assert_eq!(page_scroll(&mut harness).offset, 0.0);
    assert_eq!(harness.app.settings_navigation.active, Section::General);
    assert!(harness.has("Settings"));

    harness.pick("Language", 1);
    harness.click("Passwörter");
    harness.redraw();
    assert_eq!(harness.app.settings_navigation.active, Section::Passwords);
    assert_heading_on_top(&mut harness, "Passwörter");
}

#[test]
fn the_highlight_follows_scrolling() {
    let mut harness = settings_page("navigation-scroll");
    harness.resize(SHORT);
    let mut seen = vec![harness.app.settings_navigation.active];
    for _ in 0..200 {
        wheel(&mut harness, 60.0);
        let active = harness.app.settings_navigation.active;
        if seen.last() != Some(&active) {
            seen.push(active);
        }
        let scroll = page_scroll(&mut harness);
        if scroll.offset >= scroll.max {
            break;
        }
    }
    assert_eq!(seen.first(), Some(&Section::General));
    assert_eq!(seen.last(), Some(&Section::Updates));
    for section in [
        Section::Transfers,
        Section::Connections,
        Section::Passwords,
        Section::Editor,
    ] {
        assert!(seen.contains(&section), "{section:?} missing in {seen:?}");
    }
    let order = |section: &Section| Section::ALL.iter().position(|item| item == section);
    assert!(
        seen.windows(2)
            .all(|pair| order(&pair[0]) < order(&pair[1]))
    );

    harness.click("Connections");
    harness.redraw();
    assert_eq!(harness.app.settings_navigation.active, Section::Connections);
    wheel(&mut harness, -100.0);
    assert_eq!(harness.app.settings_navigation.active, Section::Transfers);
    harness.scroll_settings(0.0);
    harness.redraw();
    assert_eq!(harness.app.settings_navigation.active, Section::General);
}

#[test]
fn narrow_windows_show_a_section_picker_instead() {
    let mut harness = settings_page("navigation-narrow");
    let count = |harness: &mut Harness| {
        harness
            .texts()
            .iter()
            .filter(|text| *text == "Passwords")
            .count()
    };
    assert_eq!(count(&mut harness), 2);

    harness.resize(NARROW);
    assert_eq!(count(&mut harness), 1);
    let viewport = page_scroll(&mut harness).viewport;
    assert!(viewport.x < 1.0 && viewport.width >= NARROW.width - 1.0);
    let height = FONT_SIZE * LINE_HEIGHT + PICK_LIST_PADDING;
    let picker = Point::new(viewport.center_x(), viewport.y - 1.0 - 12.0 - height / 2.0);
    harness.pick_at(picker, 3, Section::ALL.len(), FONT_SIZE);
    harness.redraw();
    assert_eq!(harness.app.settings_navigation.active, Section::Passwords);
    assert_heading_on_top(&mut harness, "Passwords");

    wheel(&mut harness, 2000.0);
    assert_eq!(harness.app.settings_navigation.active, Section::Updates);

    harness.resize(VIEWPORT);
    assert_eq!(count(&mut harness), 2);
}

// Narrow rows

const STACK_WIDTHS: [f32; 5] = [480.0, 560.0, 640.0, 760.0, 1280.0];
const STACKED_BELOW: f32 = 720.0;
const SETTINGS_LABEL_WIDTH: f32 = 160.0;
const SETTINGS_PICKER_WIDTH: f32 = 380.0;
const PICKER_CHROME: f32 = FONT_SIZE + 3.0 * 10.0;

fn picker_bounds(harness: &mut Harness) -> (Rectangle, Option<Rectangle>) {
    let wanted = widget::Id::new(crate::ui::SECRETS_PICKER_ID);
    harness
        .search(
            move |candidate: Candidate<'_>| match candidate {
                Candidate::Container {
                    id: Some(id),
                    bounds,
                    visible_bounds,
                } if *id == wanted => Some((bounds, visible_bounds)),
                _ => None,
            },
            false,
        )
        .pop()
        .expect("the password store picker is missing")
}

fn label_width(content: &str) -> f32 {
    use iced_test::core::alignment::Vertical;
    use iced_test::core::text::{self, Paragraph as _};

    <Renderer as text::Renderer>::Paragraph::with_text(text::Text {
        content,
        bounds: Size::INFINITE,
        size: Pixels(FONT_SIZE),
        line_height: text::LineHeight::default(),
        font: Font::with_name("Fira Sans"),
        align_x: text::Alignment::Default,
        align_y: Vertical::Center,
        shaping: text::Shaping::default(),
        wrapping: text::Wrapping::default(),
    })
    .min_width()
}

fn german_settings(name: &str) -> Harness {
    let mut harness = Harness::start(name, Layout::Modern, |root| {
        Settings {
            language: Some("de".to_string()),
            ..Settings::default()
        }
        .save(&root.config())
        .expect("saving the settings failed");
    });
    harness.click("Einstellungen");
    assert_eq!(harness.app.page, Page::Settings);
    harness
}

#[test]
fn narrow_windows_stack_the_setting_rows() {
    let backend_key = if cfg!(windows) {
        "settings.secrets.keyring.windows"
    } else {
        "settings.secrets.keyring"
    };
    for german in [false, true] {
        let mut harness = if german {
            german_settings("stacked-de")
        } else {
            settings_page("stacked-en")
        };
        let label = harness.app.strings.get("settings.secrets").to_string();
        let value = harness.app.strings.get(backend_key).to_string();
        let needed = label_width(&value) + PICKER_CHROME;
        for width in STACK_WIDTHS {
            harness.resize(Size::new(width, 860.0));
            let case = format!("{value} at {width} px");
            harness.bounds(&label);
            let caption = harness.find_texts(&label)[0].0;
            let (picker, visible) = picker_bounds(&mut harness);
            let viewport = page_scroll(&mut harness).viewport;
            if width < STACKED_BELOW {
                assert!(
                    picker.y >= caption.y + caption.height,
                    "{case}: not stacked"
                );
                assert!((picker.x - caption.x).abs() < 1.0, "{case}: not aligned");
            } else {
                assert!(
                    (picker.center_y() - caption.center_y()).abs() < picker.height / 2.0,
                    "{case}: not side by side"
                );
                assert!(picker.x >= caption.x + SETTINGS_LABEL_WIDTH, "{case}");
            }
            let visible = visible.unwrap_or_else(|| panic!("{case}: the picker is hidden"));
            assert!(
                visible.width + 0.5 >= picker.width,
                "{case}: the picker is cut off"
            );
            assert!(
                picker.x + picker.width <= viewport.x + viewport.width,
                "{case}"
            );
            assert!(picker.width <= SETTINGS_PICKER_WIDTH + 0.5, "{case}");
            assert!(
                picker.width >= needed,
                "{case}: {} px is narrower than the {needed} px the value needs",
                picker.width
            );
        }
    }
}
