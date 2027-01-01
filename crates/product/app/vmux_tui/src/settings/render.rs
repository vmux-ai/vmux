use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::{AnsiFgBg, AnsiFgBgBold, DisplayWidth, Theme, TruncatedText};
use crate::world::Rect;

use super::body::SettingsBodyCanvas;
use super::footer::SettingsFooterCanvas;
use super::rows::SettingsRowList;
use super::{SettingsModal, SettingsRow};

pub struct SettingsCanvas<'a> {
    pub out: &'a mut String,
    pub theme: Theme,
    pub modal: &'a SettingsModal,
    pub ws: Rect,
    pub state: &'a SettingsUiState,
    pub hits: &'a mut HitMap,
}

impl From<SettingsCanvas<'_>> for () {
    fn from(canvas: SettingsCanvas<'_>) -> Self {
        let ws = canvas.ws;
        if ws.w < 24 || ws.h < 8 {
            return;
        }
        let modal = canvas.modal;
        let state = canvas.state;
        let theme = canvas.theme;
        let box_w = ws.w.saturating_sub(4).clamp(44, 96).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 32).min(ws.h);
        let modal_rect = Rect {
            x: ws.x + ws.w.saturating_sub(box_w) / 2,
            y: ws.y + ws.h.saturating_sub(box_h) / 2,
            w: box_w,
            h: box_h,
        };
        canvas.hits.settings_modal_rect = Some(modal_rect);
        let inner_w = usize::from(box_w.saturating_sub(2));
        let side_w = if inner_w >= 52 {
            (inner_w * 26 / 100).clamp(16, 22)
        } else {
            0
        };
        let field_w = inner_w.saturating_sub(if side_w > 0 { side_w + 1 } else { 0 });
        canvas.hits.settings_split_x = modal_rect.x + 1 + side_w as u16;
        let body_h = usize::from(box_h.saturating_sub(4)).max(1);
        let rows = Vec::<SettingsRow>::from(SettingsRowList {
            state,
            section_index: modal.section_index,
        });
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
        let p = theme.palette;
        let search_tag = if modal.searching {
            format!(" /{}_ ", modal.search_query)
        } else if !modal.search_query.is_empty() {
            format!(" /{} ", modal.search_query)
        } else {
            String::new()
        };
        let right = " Esc close ";
        let title_budget = inner_w.saturating_sub(1 + DisplayWidth::from(right).0);
        let title = String::from(TruncatedText(
            &format!(" ⚙ Settings{search_tag}"),
            title_budget,
        ));
        let used = 1 + DisplayWidth::from(&title).0 + DisplayWidth::from(right).0;
        let fill = inner_w.saturating_sub(used);
        let _ = write!(
            canvas.out,
            "\x1b[{};{}H{}{}{}{}",
            modal_rect.y,
            modal_rect.x,
            String::from(AnsiFgBg(theme, p.primary, p.header, "╭─")),
            String::from(AnsiFgBgBold(theme, p.fg, p.header, &title)),
            String::from(AnsiFgBg(theme, p.primary, p.header, &"─".repeat(fill))),
            String::from(AnsiFgBg(theme, p.muted, p.header, &format!("{right}╮")))
        );
        () = <()>::from(SettingsBodyCanvas {
            out: canvas.out,
            theme,
            modal,
            rect: modal_rect,
            side_w,
            field_w,
            body_h,
            state,
            rows: &rows,
            active_section,
            active_row,
            scroll,
            hits: canvas.hits,
        });
        () = <()>::from(SettingsFooterCanvas {
            out: canvas.out,
            theme,
            modal,
            rect: modal_rect,
            inner_w,
            rows: &rows,
            active_row,
        });
    }
}
