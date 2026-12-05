use std::time::Instant;

use crate::session::TuiDisplay;
use crate::theme::{BarPosition, Theme};
use crate::world::Rect;

use super::RenderedFrame;

impl RenderedFrame {
    pub(super) const MIN_COLS: u16 = 20;
    pub(super) const MIN_ROWS: u16 = 6;
    pub(crate) const SIDEBAR_MIN_WIDTH: u16 = 16;

    pub(crate) fn is_too_small(cols: u16, rows: u16) -> bool {
        cols < Self::MIN_COLS || rows < Self::MIN_ROWS
    }

    pub(crate) fn clamp_sidebar_width(cols: u16, requested: u16) -> u16 {
        let max_w = (cols / 2).max(20).min(cols.saturating_sub(Self::MIN_COLS));
        let min_w = Self::SIDEBAR_MIN_WIDTH.min(max_w);
        requested.clamp(min_w, max_w)
    }

    pub(crate) fn layout_rects(
        cols: u16,
        rows: u16,
        sidebar_open: bool,
        header_open: bool,
        bar_position: BarPosition,
        sidebar_width: Option<u16>,
    ) -> (Option<Rect>, Option<Rect>, Rect) {
        let width = cols.max(1);
        let height = rows.max(1);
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

    pub(crate) fn commit(&mut self, display: &mut TuiDisplay, frame: String) {
        display.last_render = Instant::now();
        if !display.full_clear && frame == self.content {
            self.pending_flush = false;
            return;
        }
        self.full_clear = display.full_clear;
        display.full_clear = false;
        self.content = frame;
        self.pending_flush = true;
    }
}
