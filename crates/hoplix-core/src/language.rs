use std::collections::HashMap;

use crate::key_value;

// Constants

pub const ENGLISH_CODE: &str = "en";
pub const FILE_EXTENSION: &str = "lang";
pub const NAME_KEY: &str = "language.name";
pub const FALLBACK_KEY: &str = "language.fallback";
pub const DIRECTION_KEY: &str = "language.direction";
pub const STANDARD_CATEGORY: &str = "standard";
pub const TITLE_PREFIX: &str = "# Hoplix language file: ";
pub const CATEGORY_PREFIX: &str = "# Category: ";
pub const REVIEWED_BY_PREFIX: &str = "# Reviewed by: ";
const RIGHT_TO_LEFT: &str = "rtl";
const NO_REVIEWER: &str = "-";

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
    pub title: Option<String>,
    pub category: String,
    pub reviewers: Vec<String>,
    pub entries: HashMap<String, String>,
}

// Parsing

impl LanguageFile {
    pub fn parse(code: &str, text: &str) -> Self {
        let mut file = Self {
            code: code.to_string(),
            category: STANDARD_CATEGORY.to_string(),
            entries: key_value::parse(text).into_iter().collect(),
            ..Self::default()
        };
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.trim();
            if let Some(title) = line.strip_prefix(TITLE_PREFIX) {
                file.title = Some(title.trim().to_string());
            } else if let Some(category) = line.strip_prefix(CATEGORY_PREFIX) {
                category.trim().clone_into(&mut file.category);
            } else if let Some(reviewers) = line.strip_prefix(REVIEWED_BY_PREFIX) {
                file.reviewers.extend(
                    reviewers
                        .split(',')
                        .map(str::trim)
                        .filter(|reviewer| !reviewer.is_empty() && *reviewer != NO_REVIEWER)
                        .map(|reviewer| reviewer.trim_start_matches('@').to_string()),
                );
            }
        }
        file
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn name(&self) -> &str {
        self.get(NAME_KEY).unwrap_or(&self.code)
    }

    pub fn english_name(&self) -> &str {
        self.title
            .as_deref()
            .and_then(|title| title.strip_suffix(&format!("({})", self.code)))
            .map_or_else(|| self.name(), str::trim)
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
    fn parses_header_entries_and_direction() {
        let file = LanguageFile::parse(
            "ar-x-test",
            "# Hoplix language file: Test Arabic (ar-x-test)\n# Category: fun\n# Reviewed by: @Someone, Other\nlanguage.name = Test\nlanguage.fallback = de\nlanguage.direction = RTL\nkey = a = b\n",
        );
        assert_eq!(file.title.as_deref(), Some("Test Arabic (ar-x-test)"));
        assert_eq!(file.english_name(), "Test Arabic");
        assert_eq!(file.name(), "Test");
        assert_eq!(file.category, "fun");
        assert_eq!(file.reviewers, ["Someone", "Other"]);
        assert_eq!(file.fallback(), Some("de"));
        assert_eq!(file.direction(), Direction::RightToLeft);
        assert_eq!(file.get("key"), Some("a = b"));
    }

    #[test]
    fn missing_header_uses_defaults() {
        let file = LanguageFile::parse("xx", "# Reviewed by: -\nlanguage.fallback =\n");
        assert_eq!(file.title, None);
        assert_eq!(file.english_name(), "xx");
        assert_eq!(file.category, STANDARD_CATEGORY);
        assert!(file.reviewers.is_empty());
        assert_eq!(file.fallback(), None);
        assert_eq!(file.direction(), Direction::LeftToRight);
    }
}
