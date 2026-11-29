use iced::theme::Mode;

use super::*;
use crate::accent::{Accent, Preset, Rgb};
use crate::appearance::AccentMessage;
use crate::settings::ThemePreference;
use crate::ui::{ACCENT_HEX_ID, CUSTOM_SWATCH_ID, swatch_id};

// Helpers

fn settings_page(name: &str) -> Harness {
    let mut harness = Harness::new(name);
    harness.send(Message::ThemeSelected(ThemePreference::Light));
    harness.click("Settings");
    assert_eq!(harness.app.page, Page::Settings);
    harness
}

fn saved(harness: &Harness) -> Accent {
    Settings::load(Some(&harness.root.config())).accent
}

fn primary(harness: &Harness) -> iced::Color {
    harness.app.theme().palette().primary
}

fn container_bounds(harness: &mut Harness, id: &str) -> Option<Rectangle> {
    let wanted = widget::Id::from(id.to_string());
    harness
        .search(
            move |candidate: Candidate<'_>| match candidate {
                Candidate::Container {
                    id: Some(id),
                    visible_bounds,
                    ..
                } if *id == wanted => visible_bounds,
                _ => None,
            },
            false,
        )
        .first()
        .copied()
}

fn click_swatch(harness: &mut Harness, id: &str) {
    let bounds = container_bounds(harness, id)
        .unwrap_or_else(|| panic!("swatch {id:?} not found in {:?}", harness.texts()));
    harness.click_at(bounds.center());
}

fn fill_hex(harness: &mut Harness, value: &str) {
    let input = harness.input_bounds(ACCENT_HEX_ID);
    harness.fill_at(input.center(), value);
}

// Presets

#[test]
fn choosing_a_swatch_changes_the_theme_and_is_saved() {
    let mut harness = settings_page("accent-swatch");
    assert_eq!(harness.app.settings.accent, Accent::default());
    assert!(harness.has("Indigo (default)"));
    let original = primary(&harness);

    click_swatch(&mut harness, &swatch_id(Preset::Teal));
    assert_eq!(harness.app.settings.accent, Accent::Preset(Preset::Teal));
    assert_eq!(saved(&harness), Accent::Preset(Preset::Teal));
    assert_eq!(
        primary(&harness),
        Preset::Teal.color(Mode::Light).to_color()
    );
    assert_ne!(primary(&harness), original);
    assert!(harness.has("Teal"));
    assert!(!harness.app.accent_editor.open);

    harness.send(Message::ThemeSelected(ThemePreference::Dark));
    assert_eq!(primary(&harness), Preset::Teal.color(Mode::Dark).to_color());

    click_swatch(&mut harness, &swatch_id(Preset::Indigo));
    assert_eq!(saved(&harness), Accent::default());
    assert_eq!(primary(&harness), original);
}

#[test]
fn the_swatches_fit_a_narrow_window() {
    let mut harness = settings_page("accent-narrow");
    harness.resize(Size::new(760.0, 560.0));
    for preset in Preset::ALL {
        let bounds = container_bounds(&mut harness, &swatch_id(preset))
            .unwrap_or_else(|| panic!("{preset:?} is not visible"));
        assert!(bounds.x + bounds.width <= 760.0, "{preset:?} {bounds:?}");
    }
    click_swatch(&mut harness, &swatch_id(Preset::Orange));
    assert_eq!(saved(&harness), Accent::Preset(Preset::Orange));
}

// Custom colour

#[test]
fn a_custom_colour_applies_live_and_rejects_invalid_input() {
    let mut harness = settings_page("accent-custom");
    click_swatch(&mut harness, &swatch_id(Preset::Pink));
    harness.click("Custom…");
    assert!(harness.app.accent_editor.open);
    let pink = Preset::Pink.color(Mode::Light);
    assert_eq!(harness.app.settings.accent, Accent::Custom(pink));
    assert_eq!(harness.app.accent_editor.hex, pink.to_hex());
    assert!(container_bounds(&mut harness, CUSTOM_SWATCH_ID).is_some());

    fill_hex(&mut harness, "#3366cc");
    let blue = Rgb::from_u32(0x3366CC);
    assert_eq!(harness.app.settings.accent, Accent::Custom(blue));
    assert_eq!(saved(&harness), Accent::Custom(blue));
    assert_eq!(primary(&harness), blue.to_color());
    assert!(harness.has("Custom: #3366cc"));
    assert!(!harness.has("Enter the colour as #RRGGBB, for example #3366cc."));

    fill_hex(&mut harness, "#33zz");
    assert!(harness.app.accent_editor.invalid);
    assert!(harness.has("Enter the colour as #RRGGBB, for example #3366cc."));
    assert_eq!(harness.app.settings.accent, Accent::Custom(blue));

    harness.send(Message::Accent(AccentMessage::Hue(120.0)));
    let Accent::Custom(green) = harness.app.settings.accent else {
        panic!("the accent should stay custom");
    };
    assert!(green.green > green.red && green.green > green.blue);
    assert!(!harness.app.accent_editor.invalid);
    assert_eq!(harness.app.accent_editor.hex, green.to_hex());
    assert_eq!(saved(&harness), Accent::Custom(blue));
    harness.send(Message::Accent(AccentMessage::Released));
    assert_eq!(saved(&harness), Accent::Custom(green));

    harness.send(Message::Accent(AccentMessage::Lightness(0.95)));
    harness.send(Message::Accent(AccentMessage::Released));
    let theme = harness.app.theme();
    let base = theme.extended_palette().primary.base;
    assert!(crate::accent::contrast(base.color, base.text) >= 4.5);
    assert!(crate::accent::contrast(base.color, theme.palette().background) >= 3.0);
}

#[test]
fn a_saved_custom_colour_is_restored() {
    let mut harness = Harness::start("accent-restore", Layout::Modern, |root| {
        let settings = Settings {
            language: Some("en".to_string()),
            theme: ThemePreference::Light,
            accent: Accent::Custom(Rgb::from_u32(0x1A237E)),
            ..Settings::default()
        };
        settings.save(&root.config()).expect("saving failed");
    });
    assert!(harness.app.accent_editor.open);
    assert_eq!(harness.app.accent_editor.hex, "#1a237e");
    assert_eq!(primary(&harness), Rgb::from_u32(0x1A237E).to_color());
    harness.click("Settings");
    assert!(harness.has("Custom: #1a237e"));

    fs::write(
        harness.root.config().join("settings.conf"),
        "language = en\naccent = rainbow\n",
    )
    .expect("writing failed");
    harness.restart();
    assert_eq!(harness.app.settings.accent, Accent::default());
    assert!(!harness.app.accent_editor.open);
}

#[test]
fn portable_mode_keeps_the_accent_in_the_config_folder() {
    let mut harness = Harness::portable("accent-portable", |_| {});
    harness.click("Settings");
    click_swatch(&mut harness, &swatch_id(Preset::Graphite));
    let text = fs::read_to_string(harness.root.config().join("settings.conf"))
        .expect("reading the settings failed");
    assert!(text.contains("accent = graphite"));
    harness.restart();
    assert_eq!(
        harness.app.settings.accent,
        Accent::Preset(Preset::Graphite)
    );
}
