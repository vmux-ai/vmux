use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::{SettingsKeys, SettingsModal};

pub struct SettingsRenderer<'a>(pub &'a SettingsModal);

impl SettingsRenderer<'_> {
    pub fn draw(
        self,
        out: &mut String,
        ws: Rect,
        state: &SettingsUiState,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let modal = self.0;
        if ws.w < 24 || ws.h < 8 {
            return;
        }
        let box_w = ws.w.saturating_sub(4).clamp(44, 96).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 32).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let modal_rect = Rect {
            x: bx,
            y: by,
            w: box_w,
            h: box_h,
        };
        hits.settings_modal_rect = Some(modal_rect);
        let inner_w = usize::from(box_w.saturating_sub(2));
        let side_w = if inner_w >= 52 {
            (inner_w * 26 / 100).clamp(16, 22)
        } else {
            0
        };
        let field_w = if side_w > 0 {
            inner_w.saturating_sub(side_w + 1)
        } else {
            inner_w
        };
        hits.settings_split_x = bx + 1 + side_w as u16;
        let body_h = usize::from(box_h.saturating_sub(4)).max(1);
        let rows = SettingsKeys::current_rows(modal, state);
        let active_section = modal
            .section_index
            .min(state.sections.len().saturating_sub(1));
        let active_row = modal.row_index.min(rows.len().saturating_sub(1));
        let scroll = self.effective_scroll(active_row, body_h, rows.len());
        self.draw_frame_header(out, modal_rect, inner_w, theme);
        self.draw_body(
            out,
            modal_rect,
            side_w,
            field_w,
            body_h,
            state,
            active_section,
            &rows,
            active_row,
            scroll,
            theme,
            hits,
        );
        self.draw_frame_footer(out, modal_rect, inner_w, &rows, active_row, theme);
    }

    fn effective_scroll(&self, active_row: usize, body_h: usize, total: usize) -> usize {
        if total <= body_h {
            return 0;
        }
        let mut scroll = self.0.row_scroll.min(total.saturating_sub(body_h));
        if active_row < scroll {
            scroll = active_row;
        } else if active_row >= scroll + body_h {
            scroll = active_row + 1 - body_h;
        }
        scroll
    }

    fn draw_frame_header(&self, out: &mut String, rect: Rect, inner_w: usize, theme: Theme) {
        let p = theme.palette();
        let search_tag = if self.0.searching {
            format!(" /{}_ ", self.0.search_query)
        } else if !self.0.search_query.is_empty() {
            format!(" /{} ", self.0.search_query)
        } else {
            String::new()
        };
        let right = " Esc close ";
        let title_budget = inner_w.saturating_sub(1 + Theme::display_width(right));
        let title = Theme::truncate_ellipsis(&format!(" ⚙ Settings{search_tag}"), title_budget);
        let used = 1 + Theme::display_width(&title) + Theme::display_width(right);
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            out,
            "\x1b[{};{}H{}{}{}{}",
            rect.y,
            rect.x,
            theme.fg_bg(p.primary, p.header, "╭─"),
            theme.fg_bg_bold(p.fg, p.header, &title),
            theme.fg_bg(p.primary, p.header, &"─".repeat(fill)),
            theme.fg_bg(p.muted, p.header, &format!("{right}╮"))
        );
    }
}
