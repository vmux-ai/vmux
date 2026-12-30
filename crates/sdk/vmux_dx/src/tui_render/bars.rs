use std::fmt;
use std::time::Duration;

use super::TerminalMode;
use crate::policy::GIB;
use crate::tui_theme::{Theme, ThemeSurface};

#[derive(Clone, Copy)]
pub(crate) struct BarRenderer {
    pub(crate) mode: TerminalMode,
    pub(crate) free_bytes: u64,
    pub(crate) cache_bytes: u64,
    pub(crate) width: usize,
}

impl From<BarRenderer> for String {
    fn from(renderer: BarRenderer) -> Self {
        let theme = Theme::from(renderer.mode);
        let total = renderer
            .free_bytes
            .saturating_add(renderer.cache_bytes)
            .max(1);
        let cache_cells =
            ((renderer.cache_bytes.saturating_mul(renderer.width as u64)) / total) as usize;
        let cache_cells = cache_cells.min(renderer.width);
        let free_cells = renderer.width.saturating_sub(cache_cells);
        let cache_bar = "━".repeat(cache_cells);
        let filled = if theme.color {
            format!("{}{cache_bar}\x1b[0m", theme.palette.gold)
        } else {
            cache_bar
        };
        format!(
            "{filled}{}",
            ThemeSurface::Muted(theme, &"─".repeat(free_cells))
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct FrameSpinner(pub(super) usize);

impl From<FrameSpinner> for &'static str {
    fn from(spinner: FrameSpinner) -> Self {
        const FRAMES: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
        FRAMES[spinner.0 % FRAMES.len()]
    }
}

#[derive(Clone, Copy)]
pub(super) struct DurationFormat(pub(super) Duration);

impl fmt::Display for DurationFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let millis = self.0.as_millis();
        if millis < 1000 {
            return write!(f, "{:.1}s", millis as f64 / 1000.0);
        }
        let secs = self.0.as_secs();
        if secs < 60 {
            return write!(f, "{:.1}s", self.0.as_secs_f64());
        }
        let mins = secs / 60;
        let rem = secs % 60;
        write!(f, "{mins}m {rem:02}s")
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ByteSize(pub(crate) u64);

impl From<ByteSize> for f64 {
    fn from(size: ByteSize) -> Self {
        size.0 as f64 / GIB as f64
    }
}
