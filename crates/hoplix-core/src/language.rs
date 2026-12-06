use std::collections::HashMap;

use crate::key_value;

// Constants

pub const ENGLISH_CODE: &str = "en";
pub const FILE_EXTENSION: &str = "lang";
pub const NAME_KEY: &str = "language.name";
pub const FALLBACK_KEY: &str = "language.fallback";
pub const DIRECTION_KEY: &str = "language.direction";
const RIGHT_TO_LEFT: &str = "rtl";

// Types

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    LeftToRight,
    RightToLeft,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LanguageFile {
    pub code: String,
    pub entries: HashMap<String, String>,
}

// Parsing

impl LanguageFile {
    pub fn parse(code: &str, text: &str) -> Self {
        Self {
            code: code.to_string(),
            entries: key_value::parse(text).into_iter().collect(),
        }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn name(&self) -> &str {
        self.get(NAME_KEY).unwrap_or(&self.code)
    }

    pub fn fallback(&self) -> Option<&str> {
        self.get(FALLBACK_KEY).filter(|code| !code.is_empty())
    }

    pub fn direction(&self) -> Direction {
        match self.get(DIRECTION_KEY) {
            Some(value) if value.eq_ignore_ascii_case(RIGHT_TO_LEFT) => Direction::RightToLeft,
            _ => Direction::LeftToRight,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Parsing

    #[test]
    fn parses_entries_and_direction() {
        let file = LanguageFile::parse(
            "ar-x-test",
            "# Hoplix language file: Test Arabic (ar-x-test)\nlanguage.name = Test\nlanguage.fallback = de\nlanguage.direction = RTL\nkey = a = b\n",
        );
        assert_eq!(file.name(), "Test");
        assert_eq!(file.fallback(), Some("de"));
        assert_eq!(file.direction(), Direction::RightToLeft);
        assert_eq!(file.get("key"), Some("a = b"));
    }

    #[test]
    fn missing_entries_use_defaults() {
        let file = LanguageFile::parse("xx", "# Reviewed by: -\nlanguage.fallback =\n");
        assert_eq!(file.name(), "xx");
        assert_eq!(file.fallback(), None);
        assert_eq!(file.direction(), Direction::LeftToRight);
    }
}
