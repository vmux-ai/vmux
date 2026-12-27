use std::fmt::Write as _;

use crate::theme::{BarPosition, Theme};
use crate::world::Rect;

pub(super) const MIN_COLS: u16 = 20;
pub(super) const MIN_ROWS: u16 = 6;
pub(crate) const SIDEBAR_MIN_WIDTH: u16 = 16;

#[derive(Clone, Copy)]
pub(crate) struct FrameLayout {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

impl FrameLayout {
    pub(crate) fn is_too_small(self) -> bool {
        self.cols < MIN_COLS || self.rows < MIN_ROWS
    }

    pub(super) fn render_too_small(self, theme: Theme) -> String {
        let mut out = String::from("\x1b[?25l\x1b[0m");
        let (w, h) = (usize::from(self.cols.max(1)), self.rows.max(1));
        let msg = format!(
            "Resize terminal ({}x{}; need {MIN_COLS}x{MIN_ROWS})",
            self.cols, self.rows
        );
        let mid = (h / 2).max(1);
        for y in 1..=h {
            let text = if y == mid { msg.as_str() } else { "" };
            let _ = write!(out, "\x1b[{y};1H{}", theme.panel_row(&theme.muted(text), w));
        }
        out
    }

    pub(crate) fn clamp_sidebar_width(cols: u16, requested: u16) -> u16 {
        let max_w = (cols / 2).max(20).min(cols.saturating_sub(MIN_COLS));
        let min_w = SIDEBAR_MIN_WIDTH.min(max_w);
        requested.clamp(min_w, max_w)
    }

    pub(crate) fn rects(
        self,
        sidebar_open: bool,
        header_open: bool,
        bar_position: BarPosition,
        sidebar_width: Option<u16>,
    ) -> (Option<Rect>, Option<Rect>, Rect) {
        let width = self.cols.max(1);
        let height = self.rows.max(1);
        let (default_side, _) =
            Theme::desktop_split_widths(usize::from(width), sidebar_open, 20, 20, 28);
        let show_sidebar = default_side > 0;
        let side_w = if show_sidebar {
            match sidebar_width {
                Some(requested) => Self::clamp_sidebar_width(width, requested),
                None => default_side as u16,
            }
        } else {
            0
        };
        let sidebar = show_sidebar.then_some(Rect {
            x: 1,
            y: 1,
            w: side_w,
            h: height,
        });
        let main_x = if show_sidebar { side_w + 1 } else { 1 };
        let main_w = width.saturating_sub(main_x.saturating_sub(1)).max(1);
        if !header_open || height < 3 {
            let workspace = Rect {
                x: main_x,
                y: 1,
                w: main_w,
                h: height,
            };
            return (sidebar, None, workspace);
        }
        let (tab_y, ws_y) = match bar_position {
            BarPosition::Top => (1, 2),
            BarPosition::Bottom => (height.saturating_sub(1).max(2), 1),
        };
        let bar = Rect {
            x: main_x,
            y: tab_y,
            w: main_w,
            h: 1,
        };
        let workspace = Rect {
            x: main_x,
            y: ws_y,
            w: main_w,
            h: height.saturating_sub(2).max(1),
        };
        (sidebar, Some(bar), workspace)
    }
}
