use iced::theme::Mode;
use iced::widget::{Space, button, column, container, row, slider, stack, text, text_input};
use iced::{Alignment, Color, Element, Length};

use crate::accent::{Accent, Hsl, Preset};
use crate::app::{Hoplix, Message};
use crate::appearance::AccentMessage;
use crate::i18n::Strings;
use crate::theme;
use crate::ui::menu;

// Constants

pub const HEX_INPUT_ID: &str = "settings-accent-hex";
pub const CUSTOM_SWATCH_ID: &str = "accent-custom";
const SWATCH_SIZE: f32 = 22.0;
const SWATCH_PADDING: u16 = 3;
const SWATCH_SPACING: f32 = 6.0;
const HEX_WIDTH: f32 = 110.0;
const SLIDER_LABEL_WIDTH: f32 = 96.0;
const SLIDER_VALUE_WIDTH: f32 = 48.0;
const TRACK_HEIGHT: f32 = 10.0;
const SLIDER_HEIGHT: f32 = 18.0;
const HINT_SIZE: u32 = 13;
const HUE_STOPS: [f32; 7] = [0.0, 60.0, 120.0, 180.0, 240.0, 300.0, 360.0];

// Ids

pub fn swatch_id(preset: Preset) -> String {
    format!("accent-{}", preset.key())
}

// Swatches

pub fn swatches(app: &Hoplix) -> Element<'_, Message> {
    let strings = &app.strings;
    let mode = app.effective_mode();
    let current = app.settings.accent;
    let mut swatches: Vec<Element<'_, Message>> = Preset::ALL
        .into_iter()
        .map(|preset| {
            swatch(
                swatch_id(preset),
                preset.color(mode).to_color(),
                current == Accent::Preset(preset),
                strings.get(preset.label_key()),
                AccentMessage::Preset(preset),
            )
        })
        .collect();
    if let Accent::Custom(rgb) = current {
        swatches.push(swatch(
            CUSTOM_SWATCH_ID.to_string(),
            rgb.to_color(),
            true,
            strings.get("settings.accent.custom"),
            AccentMessage::Custom,
        ));
    }
    swatches.push(
        button(text(strings.get("settings.accent.custom")))
            .style(theme::secondary_button)
            .on_press(Message::Accent(AccentMessage::Custom))
            .into(),
    );
    let name = match current {
        Accent::Preset(preset) => strings.get(preset.label_key()).to_string(),
        Accent::Custom(rgb) => {
            strings.format("settings.accent.custom_name", &[("color", &rgb.to_hex())])
        }
    };
    column![
        row(swatches)
            .spacing(SWATCH_SPACING)
            .align_y(Alignment::Center)
            .wrap(),
        text(name).size(HINT_SIZE),
    ]
    .spacing(4)
    .into()
}

fn swatch<'a>(
    id: String,
    color: Color,
    selected: bool,
    label: &'a str,
    message: AccentMessage,
) -> Element<'a, Message> {
    menu::tip(
        button(
            container(Space::new())
                .id(id)
                .width(SWATCH_SIZE)
                .height(SWATCH_SIZE)
                .style(move |theme| theme::swatch_fill(theme, color)),
        )
        .padding(SWATCH_PADDING)
        .style(move |theme, status| theme::swatch(theme, status, selected))
        .on_press(Message::Accent(message)),
        label,
    )
}

// Editor

pub fn editor(app: &Hoplix) -> Element<'_, Message> {
    let strings = &app.strings;
    let editor = &app.accent_editor;
    let accent = app.settings.accent;
    let hsl = editor.hsl;
    let current = hsl.to_rgb().to_color();

    let preview = |mode: Mode, key: &'static str| {
        container(text(strings.get(key)))
            .padding([5, 10])
            .style(move |_| theme::chip(theme::accent_pair(mode, accent)))
    };
    let mut content = column![
        row![
            text_input(strings.get("settings.accent.hex"), &editor.hex)
                .id(HEX_INPUT_ID)
                .on_input(|value| Message::Accent(AccentMessage::Hex(value)))
                .padding(6)
                .width(HEX_WIDTH),
            preview(Mode::Light, "settings.theme.light"),
            preview(Mode::Dark, "settings.theme.dark"),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);
    if editor.invalid {
        content = content.push(
            text(strings.get("settings.accent.invalid"))
                .size(HINT_SIZE)
                .style(text::danger),
        );
    }

    let hue_stops = HUE_STOPS.map(|hue| {
        Hsl {
            hue,
            saturation: 1.0,
            lightness: 0.5,
        }
        .to_rgb()
        .to_color()
    });
    let with = |saturation: f32, lightness: f32| {
        Hsl {
            saturation,
            lightness,
            ..hsl
        }
        .to_rgb()
        .to_color()
    };
    content
        .push(picker_row(
            strings.get("settings.accent.hue"),
            hue_stops.to_vec(),
            slider(0.0..=359.0, hsl.hue, |hue| {
                Message::Accent(AccentMessage::Hue(hue))
            })
            .step(1.0_f32),
            format!("{:.0}°", hsl.hue),
            current,
        ))
        .push(picker_row(
            strings.get("settings.accent.saturation"),
            vec![with(0.0, hsl.lightness), with(1.0, hsl.lightness)],
            slider(0.0..=1.0, hsl.saturation, |saturation| {
                Message::Accent(AccentMessage::Saturation(saturation))
            })
            .step(0.01_f32),
            percent(strings, hsl.saturation),
            current,
        ))
        .push(picker_row(
            strings.get("settings.accent.lightness"),
            vec![
                with(hsl.saturation, 0.0),
                with(hsl.saturation, 0.5),
                with(hsl.saturation, 1.0),
            ],
            slider(0.0..=1.0, hsl.lightness, |lightness| {
                Message::Accent(AccentMessage::Lightness(lightness))
            })
            .step(0.01_f32),
            percent(strings, hsl.lightness),
            current,
        ))
        .push(text(strings.get("settings.accent.hint")).size(HINT_SIZE))
        .into()
}

fn picker_row<'a>(
    label: &'a str,
    stops: Vec<Color>,
    control: slider::Slider<'a, f32, Message>,
    value: String,
    current: Color,
) -> Element<'a, Message> {
    let track = container(
        container(Space::new())
            .width(Length::Fill)
            .height(TRACK_HEIGHT)
            .style(move |theme| theme::color_track(theme, &stops)),
    )
    .center_y(SLIDER_HEIGHT);
    row![
        text(label).width(SLIDER_LABEL_WIDTH),
        stack![
            track,
            control
                .height(SLIDER_HEIGHT)
                .on_release(Message::Accent(AccentMessage::Released))
                .style(move |theme, _| theme::color_slider(theme, current)),
        ]
        .width(Length::Fill),
        text(value).width(SLIDER_VALUE_WIDTH),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn percent(strings: &Strings, value: f32) -> String {
    let value = format!("{:.0}", value * 100.0);
    strings.format("settings.accent.percent", &[("value", &value)])
}
