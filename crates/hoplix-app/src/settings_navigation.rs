use iced::advanced::widget::operation::{Outcome, Scrollable};
use iced::advanced::widget::{self, Id, Operation};
use iced::widget::operation::{self as scroll, AbsoluteOffset};
use iced::widget::scrollable::Viewport;
use iced::{Rectangle, Task, Vector};

use crate::app::{Hoplix, Message};

// Constants

pub const SCROLL_ID: &str = "settings-page";
pub const PAGE_PADDING: f32 = 24.0;
const ACTIVE_MARGIN: f32 = 48.0;
const SETTLED: f32 = 1.0;

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    Transfers,
    Connections,
    Passwords,
    Editor,
    Preview,
    Shortcuts,
    Updates,
}

impl Section {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Transfers,
        Self::Connections,
        Self::Passwords,
        Self::Editor,
        Self::Preview,
        Self::Shortcuts,
        Self::Updates,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::General => "settings.section.general",
            Self::Transfers => "settings.section.transfers",
            Self::Connections => "settings.section.connections",
            Self::Passwords => "settings.section.passwords",
            Self::Editor => "settings.section.editor",
            Self::Preview => "settings.section.preview",
            Self::Shortcuts => "settings.section.shortcuts",
            Self::Updates => "settings.section.updates",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::General => "settings-section-general",
            Self::Transfers => "settings-section-transfers",
            Self::Connections => "settings-section-connections",
            Self::Passwords => "settings-section-passwords",
            Self::Editor => "settings-section-editor",
            Self::Preview => "settings-section-preview",
            Self::Shortcuts => "settings-section-shortcuts",
            Self::Updates => "settings-section-updates",
        }
    }

    fn from_id(id: &Id) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|section| *id == Id::new(section.id()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NavigationState {
    pub active: Section,
    target: Option<f32>,
}

#[derive(Debug, Clone)]
pub enum NavigationMessage {
    Jump(Section),
    Scrolled(Viewport),
    Measured(Option<Section>, Measurement),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Measurement {
    offset: f32,
    max: f32,
    tops: Vec<(Section, f32)>,
}

impl Measurement {
    fn target(&self, section: Section) -> Option<f32> {
        if section == Section::General {
            return Some(0.0);
        }
        self.tops
            .iter()
            .find(|(candidate, _)| *candidate == section)
            .map(|(_, top)| top.clamp(0.0, self.max))
    }

    fn active(&self) -> Section {
        if self.max > 0.0 && self.offset >= self.max - SETTLED {
            return self.tops.last().map_or(Section::General, |(last, _)| *last);
        }
        self.tops
            .iter()
            .rev()
            .find(|(_, top)| *top <= self.offset + ACTIVE_MARGIN)
            .map_or(Section::General, |(section, _)| *section)
    }
}

// Messages

impl Hoplix {
    pub(crate) fn update_settings_navigation(
        &mut self,
        message: NavigationMessage,
    ) -> Task<Message> {
        match message {
            NavigationMessage::Jump(section) => measure().map(move |found| {
                Message::SettingsNavigation(NavigationMessage::Measured(Some(section), found))
            }),
            NavigationMessage::Measured(Some(section), found) => {
                let Some(offset) = found.target(section) else {
                    return Task::none();
                };
                self.settings_navigation.active = section;
                self.settings_navigation.target = Some(offset);
                scroll::scroll_to(SCROLL_ID, AbsoluteOffset { x: 0.0, y: offset })
            }
            NavigationMessage::Measured(None, found) => {
                self.settings_navigation.active = found.active();
                Task::none()
            }
            NavigationMessage::Scrolled(viewport) => {
                let offset = viewport.absolute_offset().y;
                if let Some(target) = self.settings_navigation.target
                    && (offset - target).abs() <= SETTLED
                {
                    return Task::none();
                }
                self.settings_navigation.target = None;
                measure().map(|found| {
                    Message::SettingsNavigation(NavigationMessage::Measured(None, found))
                })
            }
        }
    }
}

// Measuring

fn measure() -> Task<Measurement> {
    widget::operate(Measure::default())
}

#[derive(Default)]
struct Measure {
    content: Option<(Rectangle, Rectangle, Vector)>,
    tops: Vec<(Section, f32)>,
}

impl Operation<Measurement> for Measure {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Measurement>)) {
        operate(self);
    }

    fn container(&mut self, id: Option<&Id>, bounds: Rectangle) {
        if let Some(section) = id.and_then(Section::from_id) {
            self.tops.push((section, bounds.y));
        }
    }

    fn scrollable(
        &mut self,
        id: Option<&Id>,
        bounds: Rectangle,
        content_bounds: Rectangle,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id.is_some_and(|id| *id == Id::new(SCROLL_ID)) {
            self.content = Some((bounds, content_bounds, translation));
        }
    }

    fn finish(&self) -> Outcome<Measurement> {
        let Some((bounds, content, translation)) = self.content else {
            return Outcome::Some(Measurement::default());
        };
        let mut tops: Vec<(Section, f32)> = self
            .tops
            .iter()
            .map(|(section, top)| (*section, top - content.y - PAGE_PADDING))
            .collect();
        tops.sort_by(|left, right| left.1.total_cmp(&right.1));
        Outcome::Some(Measurement {
            offset: translation.y,
            max: (content.height - bounds.height).max(0.0),
            tops,
        })
    }
}

// Tests

#[cfg(test)]
mod tests {
    use super::*;

    fn measurement(offset: f32) -> Measurement {
        Measurement {
            offset,
            max: 900.0,
            tops: vec![
                (Section::General, 50.0),
                (Section::Transfers, 300.0),
                (Section::Updates, 1000.0),
            ],
        }
    }

    #[test]
    fn the_active_section_is_the_last_heading_above_the_offset() {
        assert_eq!(measurement(0.0).active(), Section::General);
        assert_eq!(measurement(260.0).active(), Section::Transfers);
        assert_eq!(measurement(899.5).active(), Section::Updates);
    }

    #[test]
    fn targets_are_clamped_to_the_scroll_range() {
        let found = measurement(0.0);
        assert_eq!(found.target(Section::General), Some(0.0));
        assert_eq!(found.target(Section::Transfers), Some(300.0));
        assert_eq!(found.target(Section::Updates), Some(900.0));
        assert_eq!(found.target(Section::Preview), None);
    }

    #[test]
    fn every_section_has_its_own_id() {
        for section in Section::ALL {
            assert_eq!(Section::from_id(&Id::new(section.id())), Some(section));
        }
    }
}
