use crate::date_time::format_utc;

// Types

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Timestamp {
    pub date: String,
    pub full: String,
}

// Formatting

pub(crate) fn timestamp(seconds: i64) -> Timestamp {
    Timestamp {
        date: format_utc(seconds, "%Y%m%d").unwrap_or_default(),
        full: format_utc(seconds, "%Y%m%dT%H%M%SZ").unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_use_the_basic_iso_format() {
        assert_eq!(
            timestamp(1_773_579_600),
            Timestamp {
                date: "20260315".to_string(),
                full: "20260315T130000Z".to_string(),
            }
        );
        assert_eq!(timestamp(0).full, "19700101T000000Z");
        assert_eq!(timestamp(951_782_400).date, "20000229");
    }
}
