use std::fmt::Write as _;

use vmux_api::terminal::TermLine;
use vmux_contract::event::TerminalViewportState;

use crate::theme::{AnsiFgBgBold, DisplayWidth, Theme};
use crate::world::PaneView;

use super::boxed_pane::BoxedPaneCanvas;
use super::term_line::{BlankTermLine, TermLinePainter};

pub(crate) struct VisibleTermLine<'a>(pub(crate) Option<&'a TermLine>);

impl<'a> From<(&'a TerminalViewportState, u16, u16, Option<u32>)> for VisibleTermLine<'a> {
    fn from(
        (viewport, screen_row, pane_rows, scroll_top): (
            &'a TerminalViewportState,
            u16,
            u16,
            Option<u32>,
        ),
    ) -> Self {
        let effective_scroll = if viewport.alt || viewport.mouse || viewport.copy_mode {
            None
        } else {
            scroll_top
        };
        let max_base = viewport
            .total_rows
            .saturating_sub(u32::from(pane_rows))
            .max(viewport.first_row);
        let base = match effective_scroll {
            Some(top) => top.clamp(viewport.first_row, max_base),
            None => max_base,
        };
        let target = base + u32::from(screen_row);
        Self(
            viewport
                .rows
                .iter()
                .find(|(row, _)| *row == target)
                .map(|(_, line)| line),
        )
    }
}

#[derive(Clone, Copy)]
struct PaneCursorCoords(Option<(u16, u16)>);

impl From<(&PaneView, &TerminalViewportState, bool)> for PaneCursorCoords {
    fn from((pane, viewport, pane_gap): (&PaneView, &TerminalViewportState, bool)) -> Self {
        let Some(cursor) = viewport.cursor.as_ref().filter(|c| c.visible) else {
            return Self(None);
        };
        let rect = pane.rect;
        let inset = u16::from(pane_gap);
        let (w, h) = (
            rect.w.saturating_sub(inset * 2),
            rect.h.saturating_sub(inset * 2),
        );
        if w == 0 || h == 0 {
            return Self(None);
        }
        let base = viewport
            .total_rows
            .saturating_sub(u32::from(h))
            .max(viewport.first_row);
        let rel_row = cursor.row.saturating_sub(base).min(u32::from(h - 1)) as u16;
        Self(Some((
            rect.y + inset + rel_row,
            rect.x + inset + cursor.col.min(w - 1),
        )))
    }
}

pub(super) struct PaneSelectionCols(pub(super) Option<(usize, usize)>);

impl From<(&PaneView, u16, usize)> for PaneSelectionCols {
    fn from((pane, screen_row, total_cols): (&PaneView, u16, usize)) -> Self {
        let Some(sel) = pane.viewport.as_ref().and_then(|vp| vp.selection) else {
            return Self(None);
        };
        let (lo_row, hi_row) = (
            sel.start_row.min(sel.end_row),
            sel.start_row.max(sel.end_row),
        );
        if screen_row < lo_row || screen_row > hi_row {
            return Self(None);
        }
        let (sr, sc, er, ec) = if sel.is_block {
            (
                lo_row,
                sel.start_col.min(sel.end_col),
                hi_row,
                sel.start_col.max(sel.end_col),
            )
        } else if (sel.start_row, sel.start_col) <= (sel.end_row, sel.end_col) {
            (sel.start_row, sel.start_col, sel.end_row, sel.end_col)
        } else {
            (sel.end_row, sel.end_col, sel.start_row, sel.start_col)
        };
        let (start, end) = if sel.is_block || sr == er {
            (usize::from(sc), usize::from(ec) + 1)
        } else if screen_row == sr {
            (usize::from(sc), total_cols)
        } else if screen_row == er {
            (0, usize::from(ec) + 1)
        } else {
            (0, total_cols)
        };
        let (start, end) = (start.min(total_cols), end.min(total_cols));
        Self((end > start).then_some((start, end)))
    }
}

pub(super) struct PaneScrollBadge<'a> {
    pub(super) pane: &'a PaneView,
    pub(super) inner_x: u16,
    pub(super) inner_y: u16,
    pub(super) inner_w: u16,
    pub(super) inner_h: u16,
    pub(super) theme: Theme,
}

impl From<PaneScrollBadge<'_>> for String {
    fn from(req: PaneScrollBadge<'_>) -> Self {
        let Some(viewport) = req.pane.viewport.as_ref() else {
            return Self::new();
        };
        let badge = if let Some(top) = req.pane.scroll_top
            && !viewport.alt
            && !viewport.mouse
            && !viewport.copy_mode
        {
            let history = viewport.total_rows.saturating_sub(u32::from(req.inner_h));
            let clamped = top.clamp(viewport.first_row, history.max(viewport.first_row));
            let offset = history.saturating_sub(clamped);
            format!(" [{offset}/{history}] ")
        } else if viewport.copy_mode {
            let line = viewport.cursor.as_ref().map_or(1, |c| c.row + 1);
            let total = viewport.total_rows.max(1);
            format!(" [{line}/{total}] ")
        } else {
            return Self::new();
        };
        let width = DisplayWidth::from(&badge).0 as u16;
        if width == 0 || width > req.inner_w {
            return Self::new();
        }
        let p = req.theme.palette;
        let x = req.inner_x + req.inner_w - width;
        let styled = String::from(AnsiFgBgBold(req.theme, p.bg, p.gold, &badge));
        format!("\x1b[{};{x}H{styled}", req.inner_y)
    }
}

pub(super) struct SplitPaneDraw<'a> {
    pub(super) pane: &'a PaneView,
    pub(super) theme: Theme,
    pub(super) dimmed: bool,
}

impl From<SplitPaneDraw<'_>> for String {
    fn from(draw: SplitPaneDraw<'_>) -> Self {
        let mut out = Self::new();
        let pane = draw.pane;
        let theme = draw.theme;
        let p = theme.palette;
        let cols = usize::from(pane.rect.w);
        let paint_bg = theme.color;
        for row_idx in 0..pane.rect.h {
            let y = pane.rect.y + row_idx;
            let sel = PaneSelectionCols::from((pane, row_idx, cols)).0;
            let content =
                match pane.viewport.as_ref().and_then(|vp| {
                    VisibleTermLine::from((vp, row_idx, pane.rect.h, pane.scroll_top)).0
                }) {
                    Some(line) => Self::from(TermLinePainter {
                        palette: p,
                        color: theme.color,
                        paint_bg,
                        dimmed: draw.dimmed,
                        selection: sel,
                        line,
                        max_cols: cols,
                    }),
                    None => Self::from(BlankTermLine {
                        cols,
                        palette: p,
                        paint_bg,
                    }),
                };
            let _ = write!(out, "\x1b[{y};{}H{content}\x1b[0m", pane.rect.x);
        }
        out.push_str(&Self::from(PaneScrollBadge {
            pane,
            inner_x: pane.rect.x,
            inner_y: pane.rect.y,
            inner_w: pane.rect.w,
            inner_h: pane.rect.h,
            theme,
        }));
        out
    }
}

#[derive(Clone, Copy)]
pub(super) struct PanesRendered(pub(super) Option<(u16, u16)>);

impl From<(&mut String, Theme, &[PaneView], bool, bool)> for PanesRendered {
    fn from(
        (out, theme, panes, pane_gap, show_cursor): (&mut String, Theme, &[PaneView], bool, bool),
    ) -> Self {
        let dim_unfocused = !pane_gap && panes.len() > 1;
        let mut cursor_pos = None;
        for pane in panes {
            if pane_gap {
                let _ = Self::from(BoxedPaneCanvas { out, theme, pane });
            } else {
                out.push_str(&String::from(SplitPaneDraw {
                    pane,
                    theme,
                    dimmed: dim_unfocused && !pane.focused,
                }));
            }
            if pane.focused
                && show_cursor
                && let Some(viewport) = &pane.viewport
                && (pane.scroll_top.is_none() || viewport.copy_mode)
            {
                cursor_pos = PaneCursorCoords::from((pane, viewport, pane_gap)).0;
            }
        }
        Self(cursor_pos)
    }
}
