use iced::theme::Mode;
use iced::theme::palette::{Pair, Primary};
use iced::{Color, color};

// Constants

pub const MIN_TEXT_CONTRAST: f32 = 4.5;
pub const MIN_UI_CONTRAST: f32 = 3.0;
pub const DARK_TEXT: Color = color!(0x1A1C22);
const WEAK_MIX: f32 = 0.4;
const LIGHT_WEAK_MIX: f32 = 0.62;
const STRONG_SHIFT: f32 = 0.08;
const MIN_STRONG_CONTRAST: f32 = 1.1;
const LIGHTNESS_STEP: f32 = 0.01;
const MAX_STEPS: usize = 100;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Preset {
    #[default]
    Indigo,
    Blue,
    Teal,
    Green,
    Purple,
    Pink,
    Orange,
    Graphite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Preset(Preset),
    Custom(Rgb),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hsl {
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Lab {
    lightness: f32,
    a: f32,
    b: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    Darker,
    Lighter,
}

// Presets

impl Preset {
    pub const ALL: [Self; 8] = [
        Self::Indigo,
        Self::Blue,
        Self::Teal,
        Self::Green,
        Self::Purple,
        Self::Pink,
        Self::Orange,
        Self::Graphite,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Indigo => "indigo",
            Self::Blue => "blue",
            Self::Teal => "teal",
            Self::Green => "green",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Orange => "orange",
            Self::Graphite => "graphite",
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Indigo => "settings.accent.indigo",
            Self::Blue => "settings.accent.blue",
            Self::Teal => "settings.accent.teal",
            Self::Green => "settings.accent.green",
            Self::Purple => "settings.accent.purple",
            Self::Pink => "settings.accent.pink",
            Self::Orange => "settings.accent.orange",
            Self::Graphite => "settings.accent.graphite",
        }
    }

    pub fn color(self, mode: Mode) -> Rgb {
        let (light, dark) = match self {
            Self::Indigo => (0x4355DB, 0x4355DB),
            Self::Blue => (0x1D66C9, 0x2B6FD6),
            Self::Teal => (0x0B7A75, 0x10807A),
            Self::Green => (0x2B7A3B, 0x2E8040),
            Self::Purple => (0x7B47C9, 0x8250D4),
            Self::Pink => (0xC2366F, 0xC93D76),
            Self::Orange => (0xB35409, 0xBA5A0C),
            Self::Graphite => (0x4F5763, 0x8B95A5),
        };
        Rgb::from_u32(match mode {
            Mode::Dark => dark,
            Mode::Light | Mode::None => light,
        })
    }
}

// Accent

impl Default for Accent {
    fn default() -> Self {
        Self::Preset(Preset::default())
    }
}

impl Accent {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if value.starts_with('#') {
            return Rgb::parse(value).map(Self::Custom);
        }
        Preset::ALL
            .into_iter()
            .find(|preset| preset.key().eq_ignore_ascii_case(value))
            .map(Self::Preset)
    }

    pub fn key(self) -> String {
        match self {
            Self::Preset(preset) => preset.key().to_string(),
            Self::Custom(rgb) => rgb.to_hex(),
        }
    }

    pub fn seed(self, mode: Mode) -> Rgb {
        match self {
            Self::Preset(preset) => preset.color(mode),
            Self::Custom(rgb) => rgb,
        }
    }

    pub fn base(self, mode: Mode, background: Color) -> Color {
        match self {
            Self::Preset(preset) => preset.color(mode).to_color(),
            Self::Custom(rgb) => fit_background(rgb.to_color(), background, MIN_UI_CONTRAST),
        }
    }
}

// Hex

impl Rgb {
    pub const fn from_u32(value: u32) -> Self {
        let [_, red, green, blue] = value.to_be_bytes();
        Self { red, green, blue }
    }

    pub fn parse(value: &str) -> Option<Self> {
        let digits = value.trim().strip_prefix('#')?;
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(digits, 16).ok().map(Self::from_u32)
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue)
    }

    pub fn to_color(self) -> Color {
        Color::from_rgb8(self.red, self.green, self.blue)
    }

    pub fn from_color(color: Color) -> Self {
        let [red, green, blue, _] = color.into_rgba8();
        Self { red, green, blue }
    }
}

// HSL

impl Hsl {
    pub fn from_rgb(rgb: Rgb) -> Self {
        let color = rgb.to_color();
        let (red, green, blue) = (color.r, color.g, color.b);
        let max = red.max(green).max(blue);
        let min = red.min(green).min(blue);
        let lightness = (max + min) / 2.0;
        let delta = max - min;
        if delta <= f32::EPSILON {
            return Self {
                hue: 0.0,
                saturation: 0.0,
                lightness,
            };
        }
        let saturation = delta / (1.0 - (2.0 * lightness - 1.0).abs());
        let hue = if max == red {
            60.0 * ((green - blue) / delta).rem_euclid(6.0)
        } else if max == green {
            60.0 * ((blue - red) / delta + 2.0)
        } else {
            60.0 * ((red - green) / delta + 4.0)
        };
        Self {
            hue: hue.rem_euclid(360.0),
            saturation: saturation.clamp(0.0, 1.0),
            lightness,
        }
    }

    pub fn to_rgb(self) -> Rgb {
        let lightness = self.lightness.clamp(0.0, 1.0);
        let saturation = self.saturation.clamp(0.0, 1.0);
        let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
        let sector = self.hue.rem_euclid(360.0) / 60.0;
        let second = chroma * (1.0 - (sector.rem_euclid(2.0) - 1.0).abs());
        let (red, green, blue) = match sector as u32 {
            0 => (chroma, second, 0.0),
            1 => (second, chroma, 0.0),
            2 => (0.0, chroma, second),
            3 => (0.0, second, chroma),
            4 => (second, 0.0, chroma),
            _ => (chroma, 0.0, second),
        };
        let offset = lightness - chroma / 2.0;
        Rgb::from_color(Color::from_rgb(
            (red + offset).clamp(0.0, 1.0),
            (green + offset).clamp(0.0, 1.0),
            (blue + offset).clamp(0.0, 1.0),
        ))
    }
}

// Contrast

fn to_linear(channel: f32) -> f32 {
    if channel <= 0.040_45 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

fn to_gamma(channel: f32) -> f32 {
    if channel <= 0.003_130_8 {
        channel * 12.92
    } else {
        1.055 * channel.powf(1.0 / 2.4) - 0.055
    }
}

pub fn luminance(color: Color) -> f32 {
    0.2126 * to_linear(color.r) + 0.7152 * to_linear(color.g) + 0.0722 * to_linear(color.b)
}

pub fn contrast(first: Color, second: Color) -> f32 {
    let (first, second) = (luminance(first), luminance(second));
    let (light, dark) = if first > second {
        (first, second)
    } else {
        (second, first)
    };
    (light + 0.05) / (dark + 0.05)
}

pub fn mix(top: Color, bottom: Color, factor: f32) -> Color {
    let factor = factor.clamp(0.0, 1.0);
    let channel = |a: f32, b: f32| to_gamma(to_linear(a) * (1.0 - factor) + to_linear(b) * factor);
    Color::from_rgb(
        channel(top.r, bottom.r),
        channel(top.g, bottom.g),
        channel(top.b, bottom.b),
    )
}

// OKLab

fn to_lab(color: Color) -> Lab {
    let (red, green, blue) = (to_linear(color.r), to_linear(color.g), to_linear(color.b));
    let long = (0.412_221_46 * red + 0.536_332_55 * green + 0.051_445_995 * blue).cbrt();
    let medium = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let short = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    Lab {
        lightness: 0.210_454_26 * long + 0.793_617_8 * medium - 0.004_072_047 * short,
        a: 1.977_998_5 * long - 2.428_592_2 * medium + 0.450_593_7 * short,
        b: 0.025_904_037 * long + 0.782_771_77 * medium - 0.808_675_77 * short,
    }
}

fn from_lab(lab: Lab) -> Color {
    let long = (lab.lightness + 0.396_337_78 * lab.a + 0.215_803_76 * lab.b).powi(3);
    let medium = (lab.lightness - 0.105_561_346 * lab.a - 0.063_854_17 * lab.b).powi(3);
    let short = (lab.lightness - 0.089_484_18 * lab.a - 1.291_485_5 * lab.b).powi(3);
    let channel = |value: f32| to_gamma(value.clamp(0.0, 1.0));
    Color::from_rgb(
        channel(4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short),
        channel(-1.268_438 * long + 2.609_757_4 * medium - 0.341_319_38 * short),
        channel(-0.004_196_086_3 * long - 0.703_418_6 * medium + 1.707_614_7 * short),
    )
}

fn mix_perceptual(top: Color, bottom: Color, factor: f32) -> Color {
    let (top, bottom) = (to_lab(top), to_lab(bottom));
    let blend = |a: f32, b: f32| a + (b - a) * factor.clamp(0.0, 1.0);
    from_lab(Lab {
        lightness: blend(top.lightness, bottom.lightness),
        a: blend(top.a, bottom.a),
        b: blend(top.b, bottom.b),
    })
}

fn shifted(color: Color, amount: f32, direction: Direction) -> Color {
    let lab = to_lab(color);
    let lightness = match direction {
        Direction::Darker => lab.lightness - amount,
        Direction::Lighter => lab.lightness + amount,
    };
    from_lab(Lab {
        lightness: lightness.clamp(0.0, 1.0),
        ..lab
    })
}

fn away_from(reference: Color, color: Color) -> Direction {
    if luminance(reference) > luminance(color) {
        Direction::Darker
    } else {
        Direction::Lighter
    }
}

fn fit_against(color: Color, reference: Color, minimum: f32, direction: Direction) -> Color {
    let mut candidate = color;
    for step in 1..=MAX_STEPS {
        if contrast(candidate, reference) >= minimum {
            return candidate;
        }
        candidate = shifted(color, LIGHTNESS_STEP * step as f32, direction);
    }
    if contrast(candidate, reference) >= minimum {
        return candidate;
    }
    match direction {
        Direction::Darker => Color::BLACK,
        Direction::Lighter => Color::WHITE,
    }
}

pub fn fit_background(color: Color, background: Color, minimum: f32) -> Color {
    fit_against(color, background, minimum, away_from(background, color))
}

fn fit_text(color: Color, background: Color) -> (Color, Color, Direction) {
    let candidates = [
        (Color::WHITE, Direction::Darker),
        (DARK_TEXT, Direction::Lighter),
    ]
    .map(|(text, direction)| {
        let fitted = fit_against(color, text, MIN_TEXT_CONTRAST, direction);
        (fitted, text, direction)
    });
    let change = |fitted: Color| (to_lab(fitted).lightness - to_lab(color).lightness).abs();
    let visible = |fitted: Color| contrast(fitted, background) >= MIN_UI_CONTRAST;
    let [first, second] = candidates;
    match (visible(first.0), visible(second.0)) {
        (true, false) => first,
        (false, true) => second,
        _ if change(second.0) < change(first.0) => second,
        _ => first,
    }
}

// Derivation

fn strong(base: Color, text: Color, direction: Direction) -> Color {
    let candidate = shifted(base, STRONG_SHIFT, direction);
    if contrast(candidate, base) >= MIN_STRONG_CONTRAST {
        return fit_against(candidate, text, MIN_TEXT_CONTRAST, direction);
    }
    let opposite = match direction {
        Direction::Darker => Direction::Lighter,
        Direction::Lighter => Direction::Darker,
    };
    (0..MAX_STEPS)
        .map(|step| shifted(base, STRONG_SHIFT + LIGHTNESS_STEP * step as f32, opposite))
        .find(|shade| {
            contrast(*shade, base) >= MIN_STRONG_CONTRAST
                && contrast(*shade, text) >= MIN_TEXT_CONTRAST
        })
        .unwrap_or_else(|| fit_against(candidate, text, MIN_TEXT_CONTRAST, direction))
}

pub fn primary(base: Color, background: Color, text: Color) -> Primary {
    let (base, on_base, direction) = fit_text(base, background);
    let strong = strong(base, on_base, direction);
    let weak = if luminance(background) > luminance(text) {
        mix_perceptual(base, background, LIGHT_WEAK_MIX)
    } else {
        mix(base, background, WEAK_MIX)
    };
    let weak = fit_against(weak, text, MIN_TEXT_CONTRAST, away_from(text, weak));
    Primary {
        base: Pair {
            color: base,
            text: on_base,
        },
        weak: Pair { color: weak, text },
        strong: Pair {
            color: strong,
            text: on_base,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Helpers

    const LIGHT_BACKGROUND: Color = color!(0xF7F7F9);
    const LIGHT_TEXT: Color = color!(0x1A1C22);
    const DARK_BACKGROUND: Color = color!(0x16181D);
    const DARK_FOREGROUND: Color = color!(0xE6E8EE);

    fn modes() -> [(Mode, Color, Color); 2] {
        [
            (Mode::Light, LIGHT_BACKGROUND, LIGHT_TEXT),
            (Mode::Dark, DARK_BACKGROUND, DARK_FOREGROUND),
        ]
    }

    fn random_colors(count: usize) -> Vec<Rgb> {
        let mut state: u64 = 0x2026_0315_1300;
        (0..count)
            .map(|_| {
                state = state
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                Rgb::from_u32((state >> 40) as u32 & 0x00FF_FFFF)
            })
            .collect()
    }

    fn assert_readable(accent: Accent) {
        for (mode, background, text) in modes() {
            let primary = primary(accent.base(mode, background), background, text);
            for pair in [primary.base, primary.strong, primary.weak] {
                assert!(
                    contrast(pair.color, pair.text) >= MIN_TEXT_CONTRAST,
                    "{accent:?} {mode:?} {pair:?}"
                );
            }
            assert!(
                contrast(primary.base.color, primary.strong.color) >= MIN_STRONG_CONTRAST,
                "{accent:?} {mode:?}"
            );
        }
    }

    // Hex

    #[test]
    fn hex_values_parse_and_format() {
        let rgb = Rgb::parse("#3366CC").expect("valid hex");
        assert_eq!(
            rgb,
            Rgb {
                red: 0x33,
                green: 0x66,
                blue: 0xCC
            }
        );
        assert_eq!(rgb.to_hex(), "#3366cc");
        assert_eq!(
            Rgb::parse(" #000000 ").map(Rgb::to_hex).as_deref(),
            Some("#000000")
        );
        for invalid in [
            "", "#", "3366cc", "#3366c", "#3366ccd", "#33 6cc", "#gg66cc", "#+366cc",
        ] {
            assert_eq!(Rgb::parse(invalid), None, "{invalid:?}");
        }
    }

    #[test]
    fn accents_parse_and_format() {
        for preset in Preset::ALL {
            let accent = Accent::Preset(preset);
            assert_eq!(Accent::parse(&accent.key()), Some(accent));
        }
        assert_eq!(Accent::parse("Blue"), Some(Accent::Preset(Preset::Blue)));
        let custom = Accent::parse("#3366cc").expect("custom accent");
        assert_eq!(custom.key(), "#3366cc");
        assert_eq!(Accent::parse("rainbow"), None);
        assert_eq!(Accent::parse("#12345"), None);
        assert_eq!(Accent::default(), Accent::Preset(Preset::Indigo));
    }

    // HSL

    #[test]
    fn hsl_round_trips() {
        for rgb in random_colors(500) {
            assert_eq!(Hsl::from_rgb(rgb).to_rgb(), rgb, "{}", rgb.to_hex());
        }
        let red = Hsl::from_rgb(Rgb::from_u32(0xFF0000));
        assert_eq!((red.hue, red.saturation, red.lightness), (0.0, 1.0, 0.5));
        let grey = Hsl::from_rgb(Rgb::from_u32(0x808080));
        assert_eq!(grey.saturation, 0.0);
        let blue = Hsl {
            hue: 240.0,
            saturation: 1.0,
            lightness: 0.5,
        };
        assert_eq!(blue.to_rgb(), Rgb::from_u32(0x0000FF));
    }

    // OKLab

    #[test]
    fn oklab_round_trips() {
        for rgb in random_colors(200) {
            assert_eq!(Rgb::from_color(from_lab(to_lab(rgb.to_color()))), rgb);
        }
        assert!((to_lab(Color::WHITE).lightness - 1.0).abs() < 0.001);
        assert!(to_lab(Color::BLACK).lightness.abs() < 0.001);
    }

    #[test]
    fn contrast_matches_wcag() {
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::WHITE, Color::WHITE) - 1.0).abs() < 0.001);
        assert!((contrast(color!(0x767676), Color::WHITE) - 4.54).abs() < 0.01);
    }

    // Derivation

    #[test]
    fn presets_keep_readable_text_and_stay_visible() {
        for preset in Preset::ALL {
            assert_readable(Accent::Preset(preset));
            for (mode, background, _) in modes() {
                let base = Accent::Preset(preset).base(mode, background);
                assert!(
                    contrast(base, background) >= MIN_UI_CONTRAST,
                    "{preset:?} {mode:?}"
                );
                assert!(
                    contrast(base, Color::WHITE).max(contrast(base, DARK_TEXT))
                        >= MIN_TEXT_CONTRAST,
                    "{preset:?}"
                );
                let primary = primary(base, background, LIGHT_TEXT);
                assert_eq!(primary.base.color, base, "{preset:?} was tuned");
            }
        }
    }

    #[test]
    fn random_custom_colors_stay_readable() {
        for rgb in random_colors(2000) {
            let accent = Accent::Custom(rgb);
            assert_readable(accent);
            for (mode, background, text) in modes() {
                let base = primary(accent.base(mode, background), background, text).base;
                assert!(
                    contrast(base.color, background) >= MIN_UI_CONTRAST,
                    "{} {mode:?}",
                    rgb.to_hex()
                );
                assert!(base.text == Color::WHITE || base.text == DARK_TEXT);
            }
        }
        for extreme in [0x000000, 0xFFFFFF, 0x808080, 0xFFFF00, 0x00FFFF, 0x0000FF] {
            assert_readable(Accent::Custom(Rgb::from_u32(extreme)));
        }
    }

    #[test]
    fn mid_tones_pick_the_readable_side() {
        let mid = Rgb::from_u32(0x2E8B57).to_color();
        let derived = primary(mid, LIGHT_BACKGROUND, LIGHT_TEXT);
        assert_eq!(derived.base.text, Color::WHITE);
        assert!(luminance(derived.base.color) < luminance(mid));
        let light = Rgb::from_u32(0xFFD54F).to_color();
        let derived = primary(light, DARK_BACKGROUND, DARK_FOREGROUND);
        assert_eq!(derived.base.text, DARK_TEXT);
        assert_eq!(derived.base.color, light);
    }

    #[test]
    fn custom_colors_get_light_and_dark_variants() {
        let navy = Accent::Custom(Rgb::from_u32(0x1A237E));
        let light = navy.base(Mode::Light, LIGHT_BACKGROUND);
        let dark = navy.base(Mode::Dark, DARK_BACKGROUND);
        assert_eq!(light, Rgb::from_u32(0x1A237E).to_color());
        assert!(luminance(dark) > luminance(light));
        let pale = Accent::Custom(Rgb::from_u32(0xBBDEFB));
        assert!(
            luminance(pale.base(Mode::Light, LIGHT_BACKGROUND))
                < luminance(pale.base(Mode::Dark, DARK_BACKGROUND))
        );
    }

    #[test]
    fn light_selection_tints_keep_the_hue() {
        let hue = |color: Color| {
            let lab = to_lab(color);
            lab.b.atan2(lab.a).to_degrees()
        };
        for preset in Preset::ALL
            .into_iter()
            .filter(|preset| *preset != Preset::Graphite)
        {
            let base = preset.color(Mode::Light).to_color();
            let weak = primary(base, LIGHT_BACKGROUND, LIGHT_TEXT).weak.color;
            let difference = (hue(weak) - hue(base)).rem_euclid(360.0);
            assert!(
                difference.min(360.0 - difference) < 10.0,
                "{preset:?} {difference}"
            );
        }
    }

    #[test]
    fn selection_tint_lies_between_accent_and_background() {
        for (mode, background, text) in modes() {
            let base = Accent::default().base(mode, background);
            let weak = primary(base, background, text).weak.color;
            let (low, high) = if luminance(base) < luminance(background) {
                (luminance(base), luminance(background))
            } else {
                (luminance(background), luminance(base))
            };
            assert!((low..=high).contains(&luminance(weak)), "{mode:?}");
        }
    }
}
