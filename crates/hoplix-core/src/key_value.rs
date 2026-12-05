use data_encoding::{HEXLOWER, HEXLOWER_PERMISSIVE};

// Types

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Section {
    pub name: String,
    pub pairs: Vec<(String, String)>,
}

impl Section {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

// Parsing

pub fn parse(text: &str) -> Vec<(String, String)> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(parse_line)
        .collect()
}

pub fn parse_sections(text: &str) -> Vec<Section> {
    let mut sections = vec![Section::default()];
    for line in text.trim_start_matches('\u{feff}').lines() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            sections.push(Section {
                name: name.trim().to_string(),
                pairs: Vec::new(),
            });
        } else if let Some(pair) = parse_line(line)
            && let Some(section) = sections.last_mut()
        {
            section.pairs.push(pair);
        }
    }
    sections
}

fn parse_line(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    (!key.is_empty()).then(|| (key.to_string(), unescape(value.trim())))
}

// Writing

pub fn write(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{key} = {}\n", escape(value)))
        .collect()
}

// Hex

pub fn to_hex(bytes: &[u8]) -> String {
    HEXLOWER.encode(bytes)
}

pub fn from_hex(text: &str) -> Option<Vec<u8>> {
    HEXLOWER_PERMISSIVE.decode(text.as_bytes()).ok()
}

// Helpers

fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => result.push('\n'),
            Some('\\') => result.push('\\'),
            Some('u') => match unicode_escape(chars.as_str()) {
                Some((code, rest)) => {
                    result.push(code);
                    chars = rest.chars();
                }
                None => result.push_str("\\u"),
            },
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

// Parsing trims each line, so leading and trailing whitespace is written as \u{..}.
// Older files never contain that sequence because backslashes were always doubled.
fn escape(value: &str) -> String {
    let inner = value.trim();
    let start = value.len() - value.trim_start().len();
    let mut result = String::with_capacity(value.len());
    for c in value[..start].chars() {
        push_whitespace(&mut result, c);
    }
    result.push_str(&inner.replace('\\', "\\\\").replace('\n', "\\n"));
    for c in value[start + inner.len()..].chars() {
        push_whitespace(&mut result, c);
    }
    result
}

fn push_whitespace(result: &mut String, c: char) {
    if c == '\n' {
        result.push_str("\\n");
    } else {
        result.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
    }
}

fn unicode_escape(rest: &str) -> Option<(char, &str)> {
    let (hex, rest) = rest.strip_prefix('{')?.split_once('}')?;
    let code = u32::from_str_radix(hex, 16)
        .ok()
        .filter(|_| (1..=6).contains(&hex.len()))?;
    Some((char::from_u32(code)?, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pairs_and_skips_comments() {
        let text = "\u{feff}# header\n\n key = value \nbroken line\n=empty key\nmulti = a\\nb\npath = C:\\\\data\n";
        assert_eq!(
            parse(text),
            [
                ("key".to_string(), "value".to_string()),
                ("multi".to_string(), "a\nb".to_string()),
                ("path".to_string(), "C:\\data".to_string()),
            ]
        );
    }

    #[test]
    fn written_pairs_parse_back() {
        let pairs = [("a", "line\nbreak".to_string()), ("b", "C:\\x".to_string())];
        let parsed = parse(&write(&pairs));
        assert_eq!(parsed[0], ("a".to_string(), "line\nbreak".to_string()));
        assert_eq!(parsed[1], ("b".to_string(), "C:\\x".to_string()));
    }

    #[test]
    fn surrounding_whitespace_round_trips() {
        let values = [
            " password ",
            "\tpath\\ ",
            "  ",
            "\n line \n",
            "\u{a0}x\u{3000}",
            "",
            "C:\\users\\u{20}",
        ];
        let pairs: Vec<(&str, String)> = values
            .iter()
            .map(|value| ("key", (*value).to_string()))
            .collect();
        let text = write(&pairs);
        assert!(text.contains("key = \\u{20}password\\u{20}\n"));
        let parsed: Vec<String> = parse(&text).into_iter().map(|(_, value)| value).collect();
        assert_eq!(parsed, values);
    }

    #[test]
    fn older_files_keep_their_meaning() {
        let text = "a = C:\\\\users\\\\u{20}\nb = \\u{zz} \\u{110000} \\u{} \\u{20\nc = \\x\n";
        assert_eq!(
            parse(text),
            [
                ("a".to_string(), "C:\\users\\u{20}".to_string()),
                (
                    "b".to_string(),
                    "\\u{zz} \\u{110000} \\u{} \\u{20".to_string()
                ),
                ("c".to_string(), "\\x".to_string()),
            ]
        );
    }

    #[test]
    fn sections_group_their_pairs() {
        let sections = parse_sections("top = 1\n[site]\nname = A\n\n[ site ]\nname = B\n# c\n");
        assert_eq!(sections.len(), 3);
        assert_eq!(sections[0].name, "");
        assert_eq!(sections[0].get("top"), Some("1"));
        assert_eq!(sections[1].name, "site");
        assert_eq!(sections[1].get("name"), Some("A"));
        assert_eq!(sections[2].name, "site");
        assert_eq!(sections[2].get("name"), Some("B"));
        assert_eq!(sections[2].get("missing"), None);
    }

    #[test]
    fn hex_round_trips_and_rejects_garbage() {
        assert_eq!(to_hex(&[0, 15, 255]), "000fff");
        assert_eq!(from_hex("000fff"), Some(vec![0, 15, 255]));
        assert_eq!(from_hex("00FF"), Some(vec![0, 255]));
        assert_eq!(from_hex("abc"), None);
        assert_eq!(from_hex("zz"), None);
        assert_eq!(from_hex(""), Some(Vec::new()));
    }
}
