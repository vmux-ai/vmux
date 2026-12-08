use std::fmt::Write as _;

use vmux_api::terminal::TermLine;
use vmux_ecs::event::{TermSelectionRange, TerminalViewportState};

use crate::theme::Theme;
use crate::world::{PaneView, Rect};

use super::RenderedFrame;

impl RenderedFrame {
    pub(super) fn draw_panes(
        out: &mut String,
        panes: &[PaneView],
        pane_gap: bool,
        theme: Theme,
        show_cursor: bool,
    ) -> Option<(u16, u16)> {
        let dim_unfocused = !pane_gap && panes.len() > 1;
        let mut cursor_pos = None;
        for pane in panes {
            if pane_gap {
                Self::draw_boxed_pane(out, pane, theme);
            } else {
                Self::draw_split_pane(out, pane, theme, dim_unfocused && !pane.focused);
            }
            if pane.focused
                && show_cursor
                && let Some(viewport) = &pane.viewport
                && (pane.scroll_top.is_none() || viewport.copy_mode)
            {
                cursor_pos = Self::cursor_coords(pane.rect, viewport, pane_gap);
            }
        }
        cursor_pos
    }

    pub(crate) fn visible_line(
        viewport: &TerminalViewportState,
        screen_row: u16,
        pane_rows: u16,
        scroll_top: Option<u32>,
    ) -> Option<&TermLine> {
        let base = match scroll_top {
            Some(top) => top,
            None => viewport
                .total_rows
                .saturating_sub(u32::from(pane_rows))
                .max(viewport.first_row),
        };
        let target = base + u32::from(screen_row);
        viewport
            .rows
            .iter()
            .find(|(row, _)| *row == target)
            .map(|(_, line)| line)
    }

    pub(super) fn selection_cols_for_row(
        selection: Option<TermSelectionRange>,
        screen_row: u16,
        total_cols: usize,
    ) -> Option<(usize, usize)> {
        let sel = selection?;
        let (lo_row, hi_row) = (
            sel.start_row.min(sel.end_row),
            sel.start_row.max(sel.end_row),
        );
        if screen_row < lo_row || screen_row > hi_row {
            return None;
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
        let start = start.min(total_cols);
        let end = end.min(total_cols);
        (end > start).then_some((start, end))
    }

    pub(super) fn scroll_badge(
        viewport: &TerminalViewportState,
        inner_h: u16,
        scroll_top: Option<u32>,
    ) -> Option<String> {
        if let Some(top) = scroll_top {
            let history = viewport.total_rows.saturating_sub(u32::from(inner_h));
            let offset = history.saturating_sub(top);
            return Some(format!(" [{offset}/{history}] "));
        }
        if viewport.copy_mode {
            let line = viewport.cursor.as_ref().map_or(1, |c| c.row + 1);
            let total = viewport.total_rows.max(1);
            return Some(format!(" [{line}/{total}] "));
        }
        None
    }

    pub(super) fn draw_scroll_badge(
        out: &mut String,
        pane: &PaneView,
        inner_x: u16,
        inner_y: u16,
        inner_w: u16,
        inner_h: u16,
        theme: Theme,
    ) {
        let Some(viewport) = pane.viewport.as_ref() else {
            return;
        };
        let Some(badge) = Self::scroll_badge(viewport, inner_h, pane.scroll_top) else {
            return;
        };
        let width = Theme::display_width(&badge) as u16;
        if width == 0 || width > inner_w {
            return;
        }
        let p = theme.palette();
        let x = inner_x + inner_w - width;
        let styled = theme.fg_bg_bold(p.bg, p.gold, &badge);
        let _ = write!(out, "\x1b[{inner_y};{x}H{styled}");
    }

    pub(super) fn cursor_coords(
        rect: Rect,
        viewport: &TerminalViewportState,
        pane_gap: bool,
    ) -> Option<(u16, u16)> {
        let cursor = viewport.cursor.as_ref()?;
        if !cursor.visible {
            return None;
        }
        let inset = u16::from(pane_gap);
        let inner_w = rect.w.saturating_sub(inset * 2);
        let inner_h = rect.h.saturating_sub(inset * 2);
        if inner_w == 0 || inner_h == 0 {
            return None;
        }
        let base = viewport
            .total_rows
            .saturating_sub(u32::from(inner_h))
            .max(viewport.first_row);
        let rel_row = cursor.row.saturating_sub(base).min(u32::from(inner_h - 1)) as u16;
        let cx = rect.x + inset + cursor.col.min(inner_w - 1);
        let cy = rect.y + inset + rel_row;
        Some((cy, cx))
    }

    pub(super) fn draw_split_pane(out: &mut String, pane: &PaneView, theme: Theme, dimmed: bool) {
        let p = theme.palette();
        let cols = usize::from(pane.rect.w);
        let paint_bg = theme.color;
        let selection = pane.viewport.as_ref().and_then(|vp| vp.selection);
        for row_idx in 0..pane.rect.h {
            let y = pane.rect.y + row_idx;
            let sel = Self::selection_cols_for_row(selection, row_idx, cols);
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, pane.rect.h, pane.scroll_top))
            {
                Some(line) => {
                    Self::render_term_line(line, cols, p, theme.color, paint_bg, dimmed, sel)
                }
                None => Self::blank_term_line(cols, p, paint_bg),
            };
            let _ = write!(out, "\x1b[{y};{}H{content}\x1b[0m", pane.rect.x);
        }
        Self::draw_scroll_badge(
            out,
            pane,
            pane.rect.x,
            pane.rect.y,
            pane.rect.w,
            pane.rect.h,
            theme,
        );
    }
}
