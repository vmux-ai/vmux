use std::fmt::Write as _;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::actions::NavigatorActions;
use super::columns::NavigatorColumns;
use super::footer::NavigatorFooter;
use super::{FileNavigator, NavigatorMode};

pub struct NavigatorRenderer<'a>(pub &'a FileNavigator);

impl NavigatorRenderer<'_> {
    pub fn draw(self, out: &mut String, ws: Rect, theme: Theme, hits: &mut HitMap) {
        if ws.w < 30 || ws.h < 8 {
            return;
        }
        let box_w = ws.w.saturating_sub(4).clamp(48, 110).min(ws.w);
        let box_h = ws.h.saturating_sub(2).clamp(12, 34).min(ws.h);
        let bx = ws.x + ws.w.saturating_sub(box_w) / 2;
        let by = ws.y + ws.h.saturating_sub(box_h) / 2;
        let rect = Rect {
            x: bx,
            y: by,
            w: box_w,
            h: box_h,
        };
        hits.nav_modal_rect = Some(rect);
        let inner_w = usize::from(box_w.saturating_sub(2));
        let (parent_w, center_w, preview_w) = Self::column_widths(inner_w);
        hits.nav_center_x = bx + 1 + if parent_w > 0 { parent_w as u16 + 1 } else { 0 };
        hits.nav_preview_x = hits.nav_center_x + center_w as u16 + 1;
        let body_h = usize::from(box_h.saturating_sub(3)).max(1);
        let visible = NavigatorActions(self.0).visible_indices();
        let scroll = self.effective_scroll(body_h, visible.len());
        self.draw_header(out, rect, inner_w, theme);
        NavigatorColumns(self.0).draw_columns(
            out,
            rect,
            (parent_w, center_w, preview_w),
            body_h,
            &visible,
            scroll,
            theme,
            hits,
        );
        NavigatorFooter(self.0).draw_footer(out, rect, inner_w, visible.len(), theme);
    }

    fn column_widths(inner_w: usize) -> (usize, usize, usize) {
        if inner_w >= 72 {
            let parent_w = (inner_w * 20 / 100).clamp(14, 22);
            let center_w = (inner_w * 38 / 100).clamp(22, 36);
            let preview_w = inner_w.saturating_sub(parent_w + center_w + 2);
            (parent_w, center_w, preview_w)
        } else {
            let center_w = (inner_w * 48 / 100).max(16);
            let preview_w = inner_w.saturating_sub(center_w + 1);
            (0, center_w, preview_w)
        }
    }

    fn effective_scroll(&self, body_h: usize, total: usize) -> usize {
        if total <= body_h {
            return 0;
        }
        let mut scroll = self.0.scroll.min(total.saturating_sub(body_h));
        if self.0.selected < scroll {
            scroll = self.0.selected;
        } else if self.0.selected >= scroll + body_h {
            scroll = self.0.selected + 1 - body_h;
        }
        scroll
    }

    fn draw_header(&self, out: &mut String, rect: Rect, inner_w: usize, theme: Theme) {
        let p = theme.palette();
        let mode_label = match &self.0.mode {
            NavigatorMode::Explore => "Files",
            NavigatorMode::PickProject => "Add Project",
            NavigatorMode::PickSettingPath { .. } => "Select Path",
        };
        let clean_filter = crate::render::SanitizedTerminalText(&self.0.filter).clean();
        let filter_tag = if self.0.filtering {
            format!(" /{clean_filter}_")
        } else if !clean_filter.is_empty() {
            format!(" /{clean_filter}")
        } else {
            String::new()
        };
        let right = " Esc close ";
        let path_budget = inner_w
            .saturating_sub(mode_label.len() + filter_tag.len() + right.len() + 8)
            .max(8);
        let dir_raw = self.0.current_dir.to_string_lossy();
        let clean_dir = crate::render::SanitizedTerminalText(&dir_raw).clean();
        let dir_text = Theme::fit_title(&clean_dir, path_budget);
        let raw_title = format!(" ⌕ {mode_label} · {dir_text}{filter_tag} ");
        let max_title = inner_w.saturating_sub(1 + Theme::display_width(right));
        let title = Theme::truncate_ellipsis(&raw_title, max_title);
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
