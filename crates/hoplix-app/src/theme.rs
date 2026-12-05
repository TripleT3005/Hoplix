use iced::theme::palette::Pair;
use iced::theme::{self, Mode};
use iced::widget::{button, container, slider};
use iced::{Background, Border, Color, Gradient, Radians, Theme, color, gradient};

use crate::accent::{self, Accent};
use crate::compare::Mark;

// Types

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub name: &'static str,
    pub background: Color,
    pub text: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
    pub info: Color,
}

// Constants

const TINT_ALPHA: f32 = 0.16;
const MARK_ALPHA: f32 = 0.08;
const MARK_TEXT_MIX: f32 = 0.25;
const DISABLED_BACKGROUND_ALPHA: f32 = 0.5;
const DISABLED_TEXT_CONTRAST: f32 = 3.2;
const MUTED_TEXT_CONTRAST: f32 = 4.8;
const SHORTCUT_TEXT_CONTRAST: f32 = 3.6;
const DIMMING_STEPS: usize = 16;

// Palettes

pub const LIGHT: Palette = Palette {
    name: "Hoplix Light",
    background: color!(0xF7F7F9),
    text: color!(0x1A1C22),
    success: color!(0x1F7A4A),
    warning: color!(0x9A5B00),
    danger: color!(0xC0262D),
    info: color!(0x2F5FB3),
};

pub const DARK: Palette = Palette {
    name: "Hoplix Dark",
    background: color!(0x16181D),
    text: color!(0xE6E8EE),
    success: color!(0x4CC38A),
    warning: color!(0xE6B450),
    danger: color!(0xF2726B),
    info: color!(0x7AA2F7),
};

// Theme

pub fn palette(mode: Mode) -> &'static Palette {
    match mode {
        Mode::Dark => &DARK,
        Mode::Light | Mode::None => &LIGHT,
    }
}

pub fn app_theme(mode: Mode, accent: Accent) -> Theme {
    let palette = palette(mode);
    let primary = accent::primary(
        accent.base(mode, palette.background),
        palette.background,
        palette.text,
    );
    Theme::custom_with_fn(
        palette.name,
        theme::Palette {
            background: palette.background,
            text: palette.text,
            primary: primary.base.color,
            success: palette.success,
            warning: palette.warning,
            danger: palette.danger,
        },
        move |palette| theme::palette::Extended {
            primary,
            ..theme::palette::Extended::generate(palette)
        },
    )
}

pub fn mode_override() -> Option<Mode> {
    match std::env::var("ICED_THEME").ok()?.as_str() {
        "Light" => Some(Mode::Light),
        "Dark" => Some(Mode::Dark),
        _ => None,
    }
}

// Styles

pub fn bar(theme: &Theme) -> container::Style {
    let palette = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(palette.background.weak.color)),
        ..container::Style::default()
    }
}

pub fn pane(theme: &Theme, focused: bool, dropping: bool) -> container::Style {
    let palette = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(if dropping {
            palette.primary.weak.color.scale_alpha(0.25)
        } else {
            palette.background.base.color
        })),
        border: Border {
            color: if focused || dropping {
                palette.primary.base.color
            } else {
                palette.background.strong.color
            },
            width: if dropping { 2.0 } else { 1.0 },
            radius: 8.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn row(theme: &Theme, selected: bool, even: bool) -> container::Style {
    let palette = theme.extended_palette();
    let background = if selected {
        Some(palette.primary.weak.color)
    } else if even {
        None
    } else {
        Some(Color {
            a: 0.35,
            ..palette.background.weak.color
        })
    };
    container::Style {
        background: background.map(Background::Color),
        text_color: selected.then_some(palette.primary.weak.text),
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub fn mark_color(theme: &Theme, mark: Mark) -> Color {
    let palette = if theme.extended_palette().is_dark {
        &DARK
    } else {
        &LIGHT
    };
    let color = match mark {
        Mark::OnlyHere => palette.success,
        Mark::NewerHere | Mark::ContentDiffers => palette.warning,
        Mark::OlderHere => palette.info,
        Mark::SizeDiffers | Mark::KindDiffers | Mark::InvalidName | Mark::Unreadable => {
            palette.danger
        }
        Mark::Equal => return palette.text,
    };
    blend(palette.text.scale_alpha(MARK_TEXT_MIX), color)
}

pub fn compared_row(theme: &Theme, selected: bool, even: bool, mark: Mark) -> container::Style {
    let style = row(theme, selected, even);
    if selected || mark == Mark::Equal {
        return style;
    }
    let base = theme.extended_palette().background.base.color;
    let tint = mark_color(theme, mark).scale_alpha(MARK_ALPHA);
    let under = match style.background {
        Some(Background::Color(color)) => blend(color, base),
        _ => base,
    };
    container::Style {
        background: Some(Background::Color(blend(tint, under))),
        ..style
    }
}

fn blend(top: Color, bottom: Color) -> Color {
    let mix = |a: f32, b: f32| a * top.a + b * (1.0 - top.a);
    Color::from_rgb(
        mix(top.r, bottom.r),
        mix(top.g, bottom.g),
        mix(top.b, bottom.b),
    )
}

pub fn notice(theme: &Theme) -> container::Style {
    tinted(theme, theme.extended_palette().danger.base.color)
}

pub fn warning(theme: &Theme) -> container::Style {
    tinted(theme, theme.extended_palette().warning.base.color)
}

pub fn highlight(theme: &Theme) -> container::Style {
    tinted(theme, theme.extended_palette().primary.base.color)
}

fn tinted(theme: &Theme, color: Color) -> container::Style {
    let palette = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(color.scale_alpha(TINT_ALPHA))),
        text_color: Some(palette.background.base.text),
        border: Border {
            color,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn secondary_button(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let base = button::Style {
        background: Some(Background::Color(palette.background.strong.color)),
        text_color: palette.background.strong.text,
        border: Border {
            radius: 2.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Active | button::Status::Pressed => base,
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(palette.background.stronger.color)),
            ..base
        },
        button::Status::Disabled => disabled(theme, base),
    }
}

pub fn danger_button(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let text_color = if palette.is_dark {
        palette.background.base.color
    } else {
        Color::WHITE
    };
    let style = button::Style {
        text_color,
        ..button::danger(theme, button::Status::Active)
    };
    match status {
        button::Status::Disabled => disabled(theme, style),
        button::Status::Hovered => button::Style {
            background: Some(Background::Color(palette.danger.strong.color)),
            ..style
        },
        button::Status::Active | button::Status::Pressed => style,
    }
}

pub fn text_button(theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Disabled => disabled(theme, button::text(theme, button::Status::Active)),
        _ => button::text(theme, status),
    }
}

pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    match status {
        button::Status::Disabled => disabled(theme, button::primary(theme, button::Status::Active)),
        _ => button::primary(theme, status),
    }
}

fn disabled(theme: &Theme, style: button::Style) -> button::Style {
    let surface = theme.extended_palette().background.base.color;
    let background = style
        .background
        .map(|background| background.scale_alpha(DISABLED_BACKGROUND_ALPHA));
    let under = match background {
        Some(Background::Color(color)) => blend(color, surface),
        _ => surface,
    };
    button::Style {
        background,
        text_color: dimmed(
            blend(style.text_color, under),
            under,
            DISABLED_TEXT_CONTRAST,
        ),
        ..style
    }
}

pub fn muted_text(theme: &Theme) -> Color {
    let palette = theme.extended_palette();
    dimmed(
        palette.background.base.text,
        palette.background.weak.color,
        MUTED_TEXT_CONTRAST,
    )
}

pub fn shortcut_text(theme: &Theme, enabled: bool) -> Color {
    let palette = theme.extended_palette();
    if enabled {
        dimmed(
            palette.background.base.text,
            palette.primary.weak.color,
            SHORTCUT_TEXT_CONTRAST,
        )
    } else {
        dimmed(
            palette.background.base.text,
            palette.background.base.color,
            DISABLED_TEXT_CONTRAST,
        )
    }
}

fn dimmed(text: Color, background: Color, target: f32) -> Color {
    if accent::contrast(text, background) <= target {
        return text;
    }
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..DIMMING_STEPS {
        let middle = (low + high) / 2.0;
        if accent::contrast(accent::mix(text, background, middle), background) >= target {
            low = middle;
        } else {
            high = middle;
        }
    }
    accent::mix(text, background, low)
}

pub fn menu(theme: &Theme) -> container::Style {
    let palette = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(palette.background.base.color)),
        text_color: Some(palette.background.base.text),
        border: Border {
            color: palette.background.strong.color,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: iced::Shadow {
            color: Color::BLACK.scale_alpha(0.2),
            offset: iced::Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
        ..container::Style::default()
    }
}

pub fn menu_item(theme: &Theme, status: button::Status) -> button::Style {
    let palette = theme.extended_palette();
    let highlighted = matches!(status, button::Status::Hovered | button::Status::Pressed);
    let style = button::Style {
        background: highlighted.then_some(Background::Color(palette.primary.weak.color)),
        text_color: if highlighted {
            palette.primary.weak.text
        } else {
            palette.background.base.text
        },
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    };
    match status {
        button::Status::Disabled => disabled(theme, style),
        _ => style,
    }
}

pub fn tab(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let palette = theme.extended_palette();
    let background = match (active, status) {
        (true, _) => Some(palette.background.base.color),
        (false, button::Status::Hovered | button::Status::Pressed) => {
            Some(palette.background.strong.color)
        }
        (false, _) => None,
    };
    button::Style {
        background: background.map(Background::Color),
        text_color: if active {
            palette.background.base.text
        } else {
            palette.background.weak.text
        },
        border: Border {
            color: if active {
                palette.primary.base.color
            } else {
                Color::TRANSPARENT
            },
            width: if active { 1.0 } else { 0.0 },
            radius: 6.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn navigation_entry(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let palette = theme.extended_palette();
    let (background, text_color) = match (active, status) {
        (true, _) => (Some(palette.primary.weak.color), palette.primary.weak.text),
        (false, button::Status::Hovered | button::Status::Pressed) => (
            Some(palette.background.strong.color),
            palette.background.strong.text,
        ),
        (false, _) => (None, palette.background.base.text),
    };
    button::Style {
        background: background.map(Background::Color),
        text_color,
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

// Accent

pub fn accent_pair(mode: Mode, accent: Accent) -> Pair {
    let palette = palette(mode);
    accent::primary(
        accent.base(mode, palette.background),
        palette.background,
        palette.text,
    )
    .base
}

pub fn swatch(theme: &Theme, status: button::Status, selected: bool) -> button::Style {
    let palette = theme.extended_palette();
    let color = match (selected, status) {
        (true, _) => palette.background.base.text,
        (false, button::Status::Hovered | button::Status::Pressed) => {
            palette.background.strongest.color
        }
        (false, _) => Color::TRANSPARENT,
    };
    button::Style {
        background: None,
        border: Border {
            color,
            width: 2.0,
            radius: f32::MAX.into(),
        },
        ..button::Style::default()
    }
}

pub fn swatch_fill(theme: &Theme, color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(color)),
        border: Border {
            color: theme.extended_palette().background.strong.color,
            width: 1.0,
            radius: f32::MAX.into(),
        },
        ..container::Style::default()
    }
}

pub fn chip(pair: Pair) -> container::Style {
    container::Style {
        background: Some(Background::Color(pair.color)),
        text_color: Some(pair.text),
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub fn color_track(theme: &Theme, stops: &[Color]) -> container::Style {
    let last = stops.len().saturating_sub(1).max(1) as f32;
    let track = stops.iter().enumerate().fold(
        gradient::Linear::new(Radians(std::f32::consts::FRAC_PI_2)),
        |track, (index, color)| track.add_stop(index as f32 / last, *color),
    );
    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(track))),
        border: Border {
            color: theme.extended_palette().background.strong.color,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn color_slider(theme: &Theme, color: Color) -> slider::Style {
    let palette = theme.extended_palette();
    slider::Style {
        rail: slider::Rail {
            backgrounds: (
                Background::Color(Color::TRANSPARENT),
                Background::Color(Color::TRANSPARENT),
            ),
            width: 8.0,
            border: Border::default(),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle { radius: 8.0 },
            background: Background::Color(color),
            border_width: 2.0,
            border_color: palette.background.base.text,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accent::{Preset, Rgb};

    fn luminance(color: Color) -> f32 {
        let channel = |value: f32| {
            if value <= 0.039_28 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        let (light, dark) = if a > b { (a, b) } else { (b, a) };
        (light + 0.05) / (dark + 0.05)
    }

    // Contrast

    #[test]
    fn text_is_readable_on_the_background() {
        for palette in [&LIGHT, &DARK] {
            assert!(
                contrast(palette.text, palette.background) >= 7.0,
                "{}",
                palette.name
            );
        }
    }

    #[test]
    fn the_default_accent_keeps_the_original_look() {
        for mode in [Mode::Light, Mode::Dark] {
            let palette = palette(mode);
            let original = theme::palette::Extended::generate(theme::Palette {
                background: palette.background,
                text: palette.text,
                primary: color!(0x4355DB),
                success: palette.success,
                warning: palette.warning,
                danger: palette.danger,
            });
            let theme = app_theme(mode, Accent::default());
            let primary = theme.extended_palette().primary;
            assert_eq!(primary.base.color, original.primary.base.color);
            assert_eq!(theme.palette().primary, original.primary.base.color);
            let weak = Rgb::from_color(primary.weak.color);
            let expected = Rgb::from_color(original.primary.weak.color);
            let tolerance = if mode == Mode::Dark { 1 } else { 16 };
            let differences = [
                weak.red.abs_diff(expected.red),
                weak.green.abs_diff(expected.green),
                weak.blue.abs_diff(expected.blue),
            ];
            assert!(
                differences
                    .into_iter()
                    .all(|difference| difference <= tolerance),
                "{mode:?} {differences:?}"
            );
            assert_eq!(theme.extended_palette().background, original.background);
        }
    }

    #[test]
    fn every_accent_keeps_rows_and_menus_readable() {
        let accents = Preset::ALL.map(Accent::Preset).into_iter().chain(
            [0x3366CC, 0xFFEB3B, 0x000000, 0xFFFFFF]
                .map(|value| Accent::Custom(Rgb::from_u32(value))),
        );
        for accent in accents {
            for mode in [Mode::Light, Mode::Dark] {
                let theme = app_theme(mode, accent);
                let selected = row(&theme, true, false);
                let background = fill(selected.background);
                let text = selected.text_color.expect("selected rows set a text color");
                assert!(contrast(text, background) >= 4.5, "{accent:?} {mode:?}");
                let item = menu_item(&theme, button::Status::Hovered);
                let highlight = fill(item.background);
                let label = contrast(item.text_color, highlight);
                assert!(label >= 4.5, "{accent:?} {mode:?}");
                let shortcut = shortcut_text(&theme, true);
                let menu_background = fill(menu(&theme).background);
                for background in [highlight, menu_background] {
                    let dimmer = contrast(shortcut, background);
                    assert!(dimmer >= 3.0, "{accent:?} {mode:?} {dimmer}");
                }
                assert!(contrast(shortcut, highlight) < label, "{accent:?} {mode:?}");
                let entry = navigation_entry(&theme, button::Status::Active, true);
                assert!(contrast(entry.text_color, fill(entry.background)) >= 4.5);
                for status in [button::Status::Active, button::Status::Hovered] {
                    let primary = button::primary(&theme, status);
                    assert!(
                        contrast(primary.text_color, fill(primary.background)) >= 4.5,
                        "{accent:?} {mode:?} {status:?}"
                    );
                }
                let base = theme.extended_palette().primary.base.color;
                assert!(
                    contrast(base, palette(mode).background) >= 3.0,
                    "{accent:?} {mode:?}"
                );
            }
        }
    }

    #[test]
    fn status_colors_are_readable_on_the_background() {
        for palette in [&LIGHT, &DARK] {
            for color in [palette.success, palette.warning, palette.danger] {
                assert!(
                    contrast(color, palette.background) >= 4.5,
                    "{} {color:?}",
                    palette.name
                );
            }
        }
    }

    fn over(color: Color, background: Color) -> Color {
        let mix = |top: f32, bottom: f32| top * color.a + bottom * (1.0 - color.a);
        Color::from_rgb(
            mix(color.r, background.r),
            mix(color.g, background.g),
            mix(color.b, background.b),
        )
    }

    fn fill(background: Option<Background>) -> Color {
        match background {
            Some(Background::Color(color)) => color,
            _ => panic!("expected a solid background"),
        }
    }

    fn surface(background: Option<Background>, base: Color) -> Color {
        match background {
            Some(Background::Color(color)) => over(color, base),
            None => base,
            _ => panic!("expected a solid background"),
        }
    }

    #[test]
    fn buttons_are_readable_and_differ_from_disabled_ones() {
        type Style = fn(&Theme, button::Status) -> button::Style;
        let styles: [(Style, bool); 5] = [
            (text_button, true),
            (secondary_button, true),
            (menu_item, true),
            (primary_button, false),
            (danger_button, false),
        ];
        let accents = Preset::ALL.map(Accent::Preset);
        for accent in accents {
            for mode in [Mode::Light, Mode::Dark] {
                let theme = app_theme(mode, accent);
                let base = palette(mode).background;
                for (index, (style, legible)) in styles.into_iter().enumerate() {
                    let active = style(&theme, button::Status::Active);
                    let background = surface(active.background, base);
                    let enabled = contrast(active.text_color, background);
                    assert!(enabled >= 4.5, "{accent:?} {mode:?} {index}");
                    let off = style(&theme, button::Status::Disabled);
                    let under = surface(off.background, base);
                    let dimmed = contrast(over(off.text_color, under), under);
                    assert!(
                        dimmed <= enabled * 0.7,
                        "{accent:?} {mode:?} {index} {dimmed} {enabled}"
                    );
                    if legible {
                        assert!(dimmed >= 3.0, "{accent:?} {mode:?} {index} {dimmed}");
                    }
                }
            }
        }
    }

    #[test]
    fn comparison_marks_are_readable_on_marked_rows() {
        let marks = [
            Mark::OnlyHere,
            Mark::NewerHere,
            Mark::OlderHere,
            Mark::SizeDiffers,
            Mark::KindDiffers,
            Mark::InvalidName,
            Mark::Unreadable,
            Mark::ContentDiffers,
        ];
        for mode in [Mode::Light, Mode::Dark] {
            let theme = app_theme(mode, Accent::default());
            let text = palette(mode).text;
            for mark in marks {
                for even in [true, false] {
                    let background = fill(compared_row(&theme, false, even, mark).background);
                    let color = mark_color(&theme, mark);
                    assert!(contrast(color, background) >= 4.5, "{mode:?} {mark:?}");
                    assert!(contrast(text, background) >= 7.0, "{mode:?} {mark:?}");
                }
            }
            let distinct: Vec<Color> = marks.iter().map(|mark| mark_color(&theme, *mark)).collect();
            assert_ne!(distinct[0], distinct[1]);
            assert_ne!(distinct[1], distinct[2]);
            assert_ne!(distinct[2], distinct[3]);
        }
    }

    #[test]
    fn notices_are_readable() {
        for mode in [Mode::Light, Mode::Dark] {
            let theme = app_theme(mode, Accent::default());
            let base = palette(mode).background;
            for style in [notice(&theme), warning(&theme)] {
                let background = over(fill(style.background), base);
                let text = style.text_color.expect("notices set a text color");
                assert!(contrast(text, background) >= 7.0, "{mode:?}");
            }
        }
    }

    #[test]
    fn muted_text_is_readable_but_quieter() {
        for mode in [Mode::Light, Mode::Dark] {
            let theme = app_theme(mode, Accent::default());
            let palette = theme.extended_palette();
            let muted = muted_text(&theme);
            for background in [palette.background.base.color, palette.background.weak.color] {
                let quiet = contrast(muted, background);
                assert!(quiet >= 4.5, "{mode:?} {quiet}");
                assert!(
                    quiet < contrast(palette.background.base.text, background) * 0.7,
                    "{mode:?}"
                );
            }
        }
    }

    // Selection

    #[test]
    fn mode_selects_the_palette() {
        assert_eq!(palette(Mode::Dark).name, "Hoplix Dark");
        assert_eq!(palette(Mode::Light).name, "Hoplix Light");
        assert_eq!(palette(Mode::None).name, "Hoplix Light");
        assert!(
            app_theme(Mode::Dark, Accent::default())
                .extended_palette()
                .is_dark
        );
        assert!(
            !app_theme(Mode::Light, Accent::default())
                .extended_palette()
                .is_dark
        );
    }

    #[test]
    fn graphite_selection_stands_out_from_grey_buttons() {
        for mode in [Mode::Light, Mode::Dark] {
            let theme = app_theme(mode, Accent::Preset(Preset::Graphite));
            let palette = theme.extended_palette();
            let selection = fill(row(&theme, true, false).background);
            let highlight = fill(menu_item(&theme, button::Status::Hovered).background);
            let button = fill(secondary_button(&theme, button::Status::Active).background);
            for color in [selection, highlight] {
                assert!(contrast(color, button) >= 1.3, "{mode:?}");
                assert!(
                    contrast(color, palette.background.base.color) >= 2.0,
                    "{mode:?}"
                );
            }
        }
    }
}
