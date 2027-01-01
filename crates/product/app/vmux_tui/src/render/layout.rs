use std::fmt::Write as _;

use crate::theme::{AnsiMuted, BarPosition, HeaderRow, Theme};
use crate::world::Rect;

pub(super) const MIN_COLS: u16 = 20;
pub(super) const MIN_ROWS: u16 = 6;
pub(crate) const SIDEBAR_MIN_WIDTH: u16 = 16;

#[derive(Clone, Copy)]
pub(crate) struct FrameLayout {
    pub(crate) cols: u16,
    pub(crate) rows: u16,
}

pub(crate) struct ClampedSidebarWidth(pub(crate) u16);

impl From<(u16, u16)> for ClampedSidebarWidth {
    fn from((cols, requested): (u16, u16)) -> Self {
        let max_w = (cols / 2).max(20).min(cols.saturating_sub(MIN_COLS));
        let min_w = SIDEBAR_MIN_WIDTH.min(max_w);
        Self(requested.clamp(min_w, max_w))
    }
}

#[derive(Clone, Copy)]
pub(super) struct TooSmallFrame {
    pub(super) layout: FrameLayout,
    pub(super) theme: Theme,
}

impl From<TooSmallFrame> for String {
    fn from(frame: TooSmallFrame) -> Self {
        let mut out = Self::from("\x1b[?25l\x1b[0m");
        let (w, h) = (
            usize::from(frame.layout.cols.max(1)),
            frame.layout.rows.max(1),
        );
        let msg = format!(
            "Resize terminal ({}x{}; need {MIN_COLS}x{MIN_ROWS})",
            frame.layout.cols, frame.layout.rows
        );
        let mid = (h / 2).max(1);
        for y in 1..=h {
            let text = if y == mid { msg.as_str() } else { "" };
            let _ = write!(
                out,
                "\x1b[{y};1H{}",
                String::from(HeaderRow(
                    frame.theme,
                    &String::from(AnsiMuted(frame.theme, text)),
                    w,
                ))
            );
        }
        out
    }
}

pub(crate) struct FrameRects(
    pub(crate) Option<Rect>,
    pub(crate) Option<Rect>,
    pub(crate) Rect,
);

impl From<(FrameLayout, bool, bool, BarPosition, Option<u16>)> for FrameRects {
    fn from(
        (layout, sidebar_open, header_open, bar_position, sidebar_width): (
            FrameLayout,
            bool,
            bool,
            BarPosition,
            Option<u16>,
        ),
    ) -> Self {
        let width = layout.cols.max(1);
        let height = layout.rows.max(1);
        let default_side = if !sidebar_open || usize::from(width) < 78 {
            0
        } else {
            ((usize::from(width) * 20) / 100).clamp(20, 28)
        };
        let show_sidebar = default_side > 0;
        let side_w = if show_sidebar {
            match sidebar_width {
                Some(requested) => ClampedSidebarWidth::from((width, requested)).0,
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
            return Self(sidebar, None, workspace);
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
        Self(sidebar, Some(bar), workspace)
    }
}
