use iced::Task;
use iced::theme::Mode;

use crate::accent::{Accent, Hsl, Preset, Rgb};
use crate::app::{Hoplix, Message};

// Types

#[derive(Debug, Clone)]
pub enum AccentMessage {
    Preset(Preset),
    Custom,
    Hex(String),
    Hue(f32),
    Saturation(f32),
    Lightness(f32),
    Released,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AccentEditor {
    pub open: bool,
    pub hex: String,
    pub hsl: Hsl,
    pub invalid: bool,
}

// Editor

impl AccentEditor {
    pub fn new(accent: Accent) -> Self {
        let rgb = accent.seed(Mode::Light);
        Self {
            open: matches!(accent, Accent::Custom(_)),
            hex: rgb.to_hex(),
            hsl: Hsl::from_rgb(rgb),
            invalid: false,
        }
    }

    fn show(&mut self, rgb: Rgb) {
        self.hex = rgb.to_hex();
        self.invalid = false;
    }
}

// Update

impl Hoplix {
    pub(crate) fn update_accent(&mut self, message: AccentMessage) -> Task<Message> {
        match message {
            AccentMessage::Preset(preset) => {
                self.settings.accent = Accent::Preset(preset);
                self.accent_editor = AccentEditor::new(self.settings.accent);
                self.save_settings();
            }
            AccentMessage::Custom => {
                let rgb = self.settings.accent.seed(self.effective_mode());
                self.settings.accent = Accent::Custom(rgb);
                self.accent_editor = AccentEditor::new(self.settings.accent);
                self.save_settings();
            }
            AccentMessage::Hex(value) => match Rgb::parse(&value) {
                Some(rgb) => {
                    self.accent_editor.hex = value;
                    self.accent_editor.hsl = Hsl::from_rgb(rgb);
                    self.accent_editor.invalid = false;
                    self.settings.accent = Accent::Custom(rgb);
                    self.save_settings();
                }
                None => {
                    self.accent_editor.hex = value;
                    self.accent_editor.invalid = true;
                }
            },
            AccentMessage::Hue(hue) => {
                self.accent_editor.hsl.hue = hue;
                self.apply_hsl();
            }
            AccentMessage::Saturation(saturation) => {
                self.accent_editor.hsl.saturation = saturation;
                self.apply_hsl();
            }
            AccentMessage::Lightness(lightness) => {
                self.accent_editor.hsl.lightness = lightness;
                self.apply_hsl();
            }
            AccentMessage::Released => self.save_settings(),
        }
        Task::none()
    }

    fn apply_hsl(&mut self) {
        let rgb = self.accent_editor.hsl.to_rgb();
        self.accent_editor.show(rgb);
        self.settings.accent = Accent::Custom(rgb);
    }

    pub(crate) fn effective_mode(&self) -> Mode {
        if self.theme().extended_palette().is_dark {
            Mode::Dark
        } else {
            Mode::Light
        }
    }
}
