use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::SettingsModal;
use super::body::SettingsBodyCanvas;
use super::footer::SettingsFooterCanvas;
use super::steps::SettingsValueStep;

pub struct SettingsCanvas<'a> {
    pub out: &'a mut String,
    pub theme: Theme,
}

impl SettingsCanvas<'_> {
    pub fn draw(
        mut self,
        modal: &SettingsModal,
        ws: Rect,
        state: &SettingsUiState,
        hits: &mut HitMap,
    ) {
        if ws.w < 24 || ws.h < 8 {
            return;
        }
        let box_w = ws.w.saturating_sub(4).clamp(44, 96).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 32).min(ws.h);
        let modal_rect = Rect {
            x: ws.x + ws.w.saturating_sub(box_w) / 2,
            y: ws.y + ws.h.saturating_sub(box_h) / 2,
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
        let field_w = inner_w.saturating_sub(if side_w > 0 { side_w + 1 } else { 0 });
        hits.settings_split_x = modal_rect.x + 1 + side_w as u16;
        let body_h = usize::from(box_h.saturating_sub(4)).max(1);
        let rows = SettingsValueStep::current_rows(modal, state);
        let active_section = modal
            .section_index
            .min(state.sections.len().saturating_sub(1));
        let active_row = modal.row_index.min(rows.len().saturating_sub(1));
        let max_scroll = rows.len().saturating_sub(body_h);
        let scroll = modal
            .row_scroll
            .min(max_scroll)
            .min(active_row)
            .max(active_row.saturating_add(1).saturating_sub(body_h));
        self.draw_frame_header(modal, modal_rect, inner_w);
        let theme = self.theme;
        SettingsBodyCanvas {
            out: self.out,
            theme,
        }
        .draw(
            modal,
            modal_rect,
            side_w,
            field_w,
            body_h,
            state,
            active_section,
            &rows,
            active_row,
            scroll,
            hits,
        );
        SettingsFooterCanvas {
            out: self.out,
            theme,
        }
        .draw(modal, modal_rect, inner_w, &rows, active_row);
    }

    fn draw_frame_header(&mut self, modal: &SettingsModal, rect: Rect, inner_w: usize) {
        let theme = self.theme;
        let p = theme.palette();
        let search_tag = if modal.searching {
            format!(" /{}_ ", modal.search_query)
        } else if !modal.search_query.is_empty() {
            format!(" /{} ", modal.search_query)
        } else {
            String::new()
        };
        let right = " Esc close ";
        let title_budget = inner_w.saturating_sub(1 + Theme::display_width(right));
        let title = Theme::truncate_ellipsis(&format!(" ⚙ Settings{search_tag}"), title_budget);
        let used = 1 + Theme::display_width(&title) + Theme::display_width(right);
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            self.out,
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
