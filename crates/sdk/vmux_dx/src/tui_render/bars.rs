use std::time::Duration;

use super::{TerminalMode, TerminalModeOps};
use crate::policy::GIB;

#[derive(Clone, Copy)]
pub(crate) struct BarRenderer(pub(crate) TerminalMode);

impl BarRenderer {
    pub(crate) fn gradient_bar(
        self,
        completed: usize,
        total: usize,
        width: usize,
        frame: usize,
    ) -> String {
        let theme = TerminalModeOps(self.0).theme();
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
                let glyph = if dist <= 1 {
                    theme.fg(rgb, "█")
                } else {
                    theme.muted("░")
                };
                bar.push_str(&glyph);
            } else if index < filled {
                bar.push_str(&theme.fg(rgb, "█"));
            } else {
                bar.push_str(&theme.muted("░"));
            }
        }
        bar
    }

    pub(crate) fn gradient_bar_permille(self, permille: u16, width: usize) -> String {
        let theme = TerminalModeOps(self.0).theme();
        let p = theme.palette();
        let clamped = usize::from(permille.min(1000));
        let filled = (clamped * width) / 1000;
        let mut bar = String::new();
        for index in 0..width {
            let rgb = p
                .primary
                .lerp(p.accent, index, width.saturating_sub(1).max(1));
            if index < filled {
                bar.push_str(&theme.fg(rgb, "█"));
            } else {
                bar.push_str(&theme.muted("░"));
            }
        }
        bar
    }

    pub(crate) fn storage_gauge(self, free_bytes: u64, cache_bytes: u64, width: usize) -> String {
        let theme = TerminalModeOps(self.0).theme();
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
}

#[derive(Clone, Copy)]
pub(super) struct FrameSpinner(pub(super) usize);

impl FrameSpinner {
    pub(super) fn glyph(self) -> &'static str {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        FRAMES[self.0 % FRAMES.len()]
    }
}

#[derive(Clone, Copy)]
pub(super) struct DurationFormat(pub(super) Duration);

impl DurationFormat {
    pub(super) fn short(self) -> String {
        let millis = self.0.as_millis();
        if millis < 1000 {
            return format!("{:.1}s", millis as f64 / 1000.0);
        }
        let secs = self.0.as_secs();
        if secs < 60 {
            return format!("{:.1}s", self.0.as_secs_f64());
        }
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    }

    pub(super) fn elapsed(self) -> String {
        let secs = self.0.as_secs();
        if secs < 60 {
            return format!("{secs}s");
        }
        let mins = secs / 60;
        let rem = secs % 60;
        format!("{mins}m {rem:02}s")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ByteSize(pub(crate) u64);

impl ByteSize {
    pub(crate) fn gib(self) -> f64 {
        self.0 as f64 / GIB as f64
    }
}
