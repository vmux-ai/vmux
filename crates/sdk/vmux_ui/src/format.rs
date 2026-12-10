use crate::i18n::{TranslationValue, translate, translate_with};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteSizeFormat(pub u64);

impl ByteSizeFormat {
    pub fn text(self) -> String {
        const KIB: f64 = 1024.0;
        const MIB: f64 = KIB * 1024.0;
        const GIB: f64 = MIB * 1024.0;
        const TIB: f64 = GIB * 1024.0;
        let bytes = self.0 as f64;
        if self.0 < 1024 {
            format!("{} B", self.0)
        } else if bytes < MIB {
            format!("{:.1} KiB", bytes / KIB)
        } else if bytes < GIB {
            format!("{:.1} MiB", bytes / MIB)
        } else if bytes < TIB {
            format!("{:.1} GiB", bytes / GIB)
        } else {
            format!("{:.1} TiB", bytes / TIB)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DurationFormat(pub u64);

impl DurationFormat {
    pub fn text(self) -> String {
        let ms = self.0;
        if ms < 1_000 {
            return format!("{ms}ms");
        }
        let total_secs = ms / 1_000;
        if total_secs < 60 {
            let tenths = (ms % 1_000) / 100;
            return if tenths == 0 {
                format!("{total_secs}s")
            } else {
                format!("{total_secs}.{tenths}s")
            };
        }
        let mins = total_secs / 60;
        let secs = total_secs % 60;
        if mins < 60 {
            return if secs == 0 {
                format!("{mins}m")
            } else {
                format!("{mins}m {secs}s")
            };
        }
        let hours = mins / 60;
        let rem_mins = mins % 60;
        if rem_mins == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {rem_mins}m")
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelativeTimeFormat(pub i64);

impl RelativeTimeFormat {
    pub fn text(self) -> String {
        let secs = self.0.unsigned_abs();
        if secs < 15 {
            return translate("format-just-now");
        }
        if secs < 60 {
            return translate_with(
                "format-seconds-ago",
                &[("count", TranslationValue::Number(secs as i64))],
            );
        }
        let mins = secs / 60;
        if mins < 60 {
            return translate_with(
                "format-minutes-ago",
                &[("count", TranslationValue::Number(mins as i64))],
            );
        }
        let hours = mins / 60;
        if hours < 24 {
            return translate_with(
                "format-hours-ago",
                &[("count", TranslationValue::Number(hours as i64))],
            );
        }
        let days = hours / 24;
        translate_with(
            "format-days-ago",
            &[("count", TranslationValue::Number(days as i64))],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_size_and_duration_formats_cover_units_cleanly() {
        assert_eq!(ByteSizeFormat(512).text(), "512 B");
        assert_eq!(ByteSizeFormat(2048).text(), "2.0 KiB");
        assert_eq!(ByteSizeFormat(5 * 1024 * 1024).text(), "5.0 MiB");
        assert_eq!(DurationFormat(250).text(), "250ms");
        assert_eq!(DurationFormat(1_500).text(), "1.5s");
        assert_eq!(DurationFormat(125_000).text(), "2m 5s");
        assert_eq!(DurationFormat(3_600_000).text(), "1h");
    }
}
