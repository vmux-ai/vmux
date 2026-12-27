use std::fmt::Write as _;

use vmux_api::terminal::TermLine;
use vmux_contract::event::TerminalViewportState;

use crate::theme::Theme;
use crate::world::PaneView;

use super::boxed_pane::BoxedPaneCanvas;
use super::term_line::TermLinePainter;

pub(crate) struct PanesCanvas<'a> {
    pub(crate) out: &'a mut String,
    pub(crate) theme: Theme,
}

impl PanesCanvas<'_> {
    pub(super) fn draw_panes(
        mut self,
        panes: &[PaneView],
        pane_gap: bool,
        show_cursor: bool,
    ) -> Option<(u16, u16)> {
        let dim_unfocused = !pane_gap && panes.len() > 1;
        let mut cursor_pos = None;
        for pane in panes {
            if pane_gap {
                BoxedPaneCanvas {
                    out: self.out,
                    theme: self.theme,
                }
                .draw_boxed_pane(pane);
            } else {
                self.draw_split_pane(pane, dim_unfocused && !pane.focused);
            }
            if pane.focused
                && show_cursor
                && let Some(viewport) = &pane.viewport
                && (pane.scroll_top.is_none() || viewport.copy_mode)
            {
                cursor_pos = PaneOverlay(pane).cursor_coords(viewport, pane_gap);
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
        viewport
            .rows
            .iter()
            .find(|(row, _)| *row == target)
            .map(|(_, line)| line)
    }

    pub(super) fn draw_split_pane(&mut self, pane: &PaneView, dimmed: bool) {
        let theme = self.theme;
        let p = theme.palette();
        let cols = usize::from(pane.rect.w);
        let paint_bg = theme.color;
        let overlay = PaneOverlay(pane);
        for row_idx in 0..pane.rect.h {
            let y = pane.rect.y + row_idx;
            let sel = overlay.selection_cols(row_idx, cols);
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, pane.rect.h, pane.scroll_top))
            {
                Some(line) => TermLinePainter {
                    palette: p,
                    color: theme.color,
                    paint_bg,
                    dimmed,
                    selection: sel,
                }
                .render(line, cols),
                None => TermLinePainter::blank_line(cols, p, paint_bg),
            };
            let _ = write!(self.out, "\x1b[{y};{}H{content}\x1b[0m", pane.rect.x);
        }
        overlay.draw_scroll_badge(
            self.out,
            pane.rect.x,
            pane.rect.y,
            pane.rect.w,
            pane.rect.h,
            theme,
        );
    }
}

pub(super) struct PaneOverlay<'a>(pub(super) &'a PaneView);

impl PaneOverlay<'_> {
    pub(super) fn cursor_coords(
        &self,
        viewport: &TerminalViewportState,
        pane_gap: bool,
    ) -> Option<(u16, u16)> {
        let cursor = viewport.cursor.as_ref().filter(|c| c.visible)?;
        let rect = self.0.rect;
        let inset = u16::from(pane_gap);
        let (w, h) = (
            rect.w.saturating_sub(inset * 2),
            rect.h.saturating_sub(inset * 2),
        );
        if w == 0 || h == 0 {
            return None;
        }
        let base = viewport
            .total_rows
            .saturating_sub(u32::from(h))
            .max(viewport.first_row);
        let rel_row = cursor.row.saturating_sub(base).min(u32::from(h - 1)) as u16;
        Some((
            rect.y + inset + rel_row,
            rect.x + inset + cursor.col.min(w - 1),
        ))
    }

    pub(super) fn selection_cols(
        &self,
        screen_row: u16,
        total_cols: usize,
    ) -> Option<(usize, usize)> {
        let sel = self.0.viewport.as_ref()?.selection?;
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
        let (start, end) = (start.min(total_cols), end.min(total_cols));
        (end > start).then_some((start, end))
    }

    pub(super) fn draw_scroll_badge(
        &self,
        out: &mut String,
        inner_x: u16,
        inner_y: u16,
        inner_w: u16,
        inner_h: u16,
        theme: Theme,
    ) {
        let Some(viewport) = self.0.viewport.as_ref() else {
            return;
        };
        let badge = if let Some(top) = self.0.scroll_top
            && !viewport.alt
            && !viewport.mouse
            && !viewport.copy_mode
        {
            let history = viewport.total_rows.saturating_sub(u32::from(inner_h));
            let clamped = top.clamp(viewport.first_row, history.max(viewport.first_row));
            let offset = history.saturating_sub(clamped);
            format!(" [{offset}/{history}] ")
        } else if viewport.copy_mode {
            let line = viewport.cursor.as_ref().map_or(1, |c| c.row + 1);
            let total = viewport.total_rows.max(1);
            format!(" [{line}/{total}] ")
        } else {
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
}
