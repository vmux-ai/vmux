use std::time::Duration;

use super::TerminalMode;
use crate::policy::GIB;

impl TerminalMode {
    pub(crate) fn gradient_bar(
        self,
        completed: usize,
        total: usize,
        width: usize,
        frame: usize,
    ) -> String {
        let theme = self.theme();
        let p = theme.palette();
        let mut bar = String::new();
        let pulse = frame % width.max(1);
        let filled = ((completed.min(total)) * width)
            .checked_div(total)
            .unwrap_or(0);
        for index in 0..width {
            let rgb = p
                .primary
                .lerp(p.accent, index, width.saturating_sub(1).max(1));
            if total == 0 {
                let dist = index.abs_diff(pulse);
                let glyph = if dist == 0 {
                    theme.fg(rgb, "■")
                } else if dist == 1 {
                    theme.fg(rgb, "▪")
                } else {
                    theme.muted("▫")
                };
                bar.push_str(&glyph);
            } else if index < filled {
                bar.push_str(&theme.fg(rgb, "■"));
            } else if index == filled && completed < total {
                let glyph = if frame.is_multiple_of(2) {
                    "■"
                } else {
                    "▪"
                };
                bar.push_str(&theme.fg(rgb, glyph));
            } else {
                bar.push_str(&theme.muted("▫"));
            }
        }
        bar
    }

    pub(crate) fn storage_gauge(self, free_bytes: u64, cache_bytes: u64, width: usize) -> String {
        let theme = self.theme();
        let total = free_bytes.saturating_add(cache_bytes).max(1);
        let cache_cells = ((cache_bytes.saturating_mul(width as u64)) / total) as usize;
        let cache_cells = cache_cells.min(width);
        let free_cells = width.saturating_sub(cache_cells);
        format!(
            "{}{}",
            theme.gold(&"━".repeat(cache_cells)),
            theme.muted(&"─".repeat(free_cells))
        )
    }

    pub(super) fn spinner(frame: usize) -> &'static str {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        FRAMES[frame % FRAMES.len()]
    }

    pub(super) fn format_duration(duration: Duration) -> String {
        let millis = duration.as_millis();
        if millis < 1000 {
            return format!("{:.1}s", millis as f64 / 1000.0);
        }
        let secs = duration.as_secs();
        if secs < 60 {
            return format!("{:.1}s", duration.as_secs_f64());
        }
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    }

    pub(crate) fn gib(bytes: u64) -> f64 {
        bytes as f64 / GIB as f64
    }
}
