use std::fmt::Write as _;

use vmux_api::terminal::TermLine;
use vmux_ecs::event::TerminalViewportState;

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
                && pane.scroll_top.is_none()
                && let Some(viewport) = &pane.viewport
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
        for row_idx in 0..pane.rect.h {
            let y = pane.rect.y + row_idx;
            let content = match pane
                .viewport
                .as_ref()
                .and_then(|vp| Self::visible_line(vp, row_idx, pane.rect.h, pane.scroll_top))
            {
                Some(line) => Self::render_term_line(line, cols, p, theme.color, paint_bg, dimmed),
                None => Self::blank_term_line(cols, p, paint_bg),
            };
            let _ = write!(out, "\x1b[{y};{}H{content}\x1b[0m", pane.rect.x);
        }
    }
}
