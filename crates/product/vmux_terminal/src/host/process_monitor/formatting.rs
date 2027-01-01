use std::fmt;

use vmux_ui::i18n::{FormattedText, Locale, TranslationValue};

#[derive(Clone, Copy)]
pub(super) struct ProcessMemory(pub(super) u64);

impl fmt::Display for ProcessMemory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mb = 1024.0 * 1024.0;
        let gb = mb * 1024.0;
        let bytes = self.0 as f64;
        if self.0 == 0 {
            f.write_str("—")
        } else if bytes < mb {
            f.write_str("<1 MB")
        } else if bytes < gb {
            write!(f, "{:.0} MB", bytes / mb)
        } else {
            write!(f, "{:.1} GB", bytes / gb)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ProcessUptime<'a>(pub(super) u64, pub(super) &'a Locale);

impl From<ProcessUptime<'_>> for String {
    fn from(ProcessUptime(seconds, locale): ProcessUptime<'_>) -> Self {
        if seconds < 60 {
            String::from(FormattedText(
                locale,
                "services-uptime-seconds",
                &[("seconds", TranslationValue::Number(seconds as i64))],
            ))
        } else if seconds < 3600 {
            String::from(FormattedText(
                locale,
                "services-uptime-minutes",
                &[
                    ("minutes", TranslationValue::Number((seconds / 60) as i64)),
                    ("seconds", TranslationValue::Number((seconds % 60) as i64)),
                ],
            ))
        } else if seconds < 86400 {
            String::from(FormattedText(
                locale,
                "services-uptime-hours",
                &[
                    ("hours", TranslationValue::Number((seconds / 3600) as i64)),
                    (
                        "minutes",
                        TranslationValue::Number(((seconds % 3600) / 60) as i64),
                    ),
                ],
            ))
        } else {
            String::from(FormattedText(
                locale,
                "services-uptime-days",
                &[
                    ("days", TranslationValue::Number((seconds / 86400) as i64)),
                    (
                        "hours",
                        TranslationValue::Number(((seconds % 86400) / 3600) as i64),
                    ),
                ],
            ))
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Sparkline {
    pub(super) line: String,
    pub(super) area: String,
}

impl From<(&[f32], f32)> for Sparkline {
    fn from((samples, minimum_span): (&[f32], f32)) -> Self {
        let samples = if samples.is_empty() {
            vec![0.0, 0.0]
        } else if samples.len() == 1 {
            vec![samples[0], samples[0]]
        } else {
            samples.to_vec()
        };
        let minimum = samples.iter().copied().fold(f32::INFINITY, f32::min);
        let maximum = samples.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let sample_span = maximum - minimum;
        let span = (sample_span * 1.1).max(minimum_span).max(1.0);
        let center = (minimum + maximum) / 2.0;
        let mut lower = center - span / 2.0;
        let mut upper = center + span / 2.0;
        if lower < 0.0 {
            upper -= lower;
            lower = 0.0;
        }
        let last = (samples.len() - 1) as f32;
        let mut points = Vec::with_capacity(samples.len());
        for (index, sample) in samples.iter().enumerate() {
            let x = index as f32 / last * 100.0;
            let y = 39.0 - ((sample - lower) / (upper - lower)).clamp(0.0, 1.0) * 37.0;
            points.push((x, y));
        }
        let mut segments = String::new();
        for index in 0..points.len() - 1 {
            let previous = points[index.saturating_sub(1)];
            let current = points[index];
            let next = points[index + 1];
            let following = points[(index + 2).min(points.len() - 1)];
            let control_a = (
                current.0 + (next.0 - previous.0) / 6.0,
                current.1 + (next.1 - previous.1) / 6.0,
            );
            let control_b = (
                next.0 - (following.0 - current.0) / 6.0,
                next.1 - (following.1 - current.1) / 6.0,
            );
            segments.push_str(&format!(
                " C {:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2}",
                control_a.0, control_a.1, control_b.0, control_b.1, next.0, next.1
            ));
        }
        let line = format!("M {:.2} {:.2}{segments}", points[0].0, points[0].1);
        let area = format!(
            "M 0 40 L {:.2} {:.2}{segments} L 100 40 Z",
            points[0].0, points[0].1
        );
        Self { line, area }
    }
}
