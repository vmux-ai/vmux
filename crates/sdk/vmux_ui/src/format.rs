use std::fmt;

use crate::i18n::{TranslationValue, translate, translate_with};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSizeFormat(pub u64);

impl fmt::Display for ByteSizeFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const KIB: f64 = 1024.0;
        const MIB: f64 = KIB * 1024.0;
        const GIB: f64 = MIB * 1024.0;
        const TIB: f64 = GIB * 1024.0;
        let bytes = self.0 as f64;
        if self.0 < 1024 {
            write!(f, "{} B", self.0)
        } else if bytes < MIB {
            write!(f, "{:.1} KiB", bytes / KIB)
        } else if bytes < GIB {
            write!(f, "{:.1} MiB", bytes / MIB)
        } else if bytes < TIB {
            write!(f, "{:.1} GiB", bytes / GIB)
        } else {
            write!(f, "{:.1} TiB", bytes / TIB)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DurationFormat(pub u64);

impl fmt::Display for DurationFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms = self.0;
        if ms < 1_000 {
            return write!(f, "{ms}ms");
        }
        let total_secs = ms / 1_000;
        if total_secs < 60 {
            let tenths = (ms % 1_000) / 100;
            return if tenths == 0 {
                write!(f, "{total_secs}s")
            } else {
                write!(f, "{total_secs}.{tenths}s")
            };
        }
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        if mins < 60 {
            return if secs == 0 {
                write!(f, "{mins}m")
            } else {
                write!(f, "{mins}m {secs}s")
            };
        }
        let hours = mins / 60;
        let rem_mins = mins % 60;
        if rem_mins == 0 {
            write!(f, "{hours}h")
        } else {
            write!(f, "{hours}h {rem_mins}m")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelativeTimeFormat(pub i64);

impl fmt::Display for RelativeTimeFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let secs = self.0.unsigned_abs();
        let text = if secs < 15 {
            translate("format-just-now")
        } else if secs < 60 {
            translate_with(
                "format-seconds-ago",
                &[("count", TranslationValue::Number(secs as i64))],
            )
        } else {
            let mins = secs / 60;
            if mins < 60 {
                translate_with(
                    "format-minutes-ago",
                    &[("count", TranslationValue::Number(mins as i64))],
                )
            } else {
                let hours = mins / 60;
                if hours < 24 {
                    translate_with(
                        "format-hours-ago",
                        &[("count", TranslationValue::Number(hours as i64))],
                    )
                } else {
                    let days = hours / 24;
                    translate_with(
                        "format-days-ago",
                        &[("count", TranslationValue::Number(days as i64))],
                    )
                }
            }
        };
        f.write_str(&text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_size_and_duration_formats_cover_units_cleanly() {
        assert_eq!(ByteSizeFormat(512).to_string(), "512 B");
        assert_eq!(ByteSizeFormat(2048).to_string(), "2.0 KiB");
        assert_eq!(ByteSizeFormat(5 * 1024 * 1024).to_string(), "5.0 MiB");
        assert_eq!(DurationFormat(250).to_string(), "250ms");
        assert_eq!(DurationFormat(1_500).to_string(), "1.5s");
        assert_eq!(DurationFormat(125_000).to_string(), "2m 5s");
        assert_eq!(DurationFormat(3_600_000).to_string(), "1h");
    }
}
