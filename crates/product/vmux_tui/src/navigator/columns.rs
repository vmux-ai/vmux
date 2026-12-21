use std::fmt::Write as _;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::FileNavigator;
use super::footer::NavigatorEntryFormat;

pub(super) struct NavigatorColumnCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) rect: Rect,
    pub(super) theme: Theme,
}

impl NavigatorColumnCanvas<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_columns(
        self,
        nav: &FileNavigator,
        widths: (usize, usize, usize),
        body_h: usize,
        visible: &[usize],
        scroll: usize,
        hits: &mut HitMap,
    ) {
        let (parent_w, center_w, preview_w) = widths;
        let theme = self.theme;
        let rect = self.rect;
        let p = theme.palette();
        let sep = theme.fg_bg(p.muted, p.header, "│");
        let parent_active = nav
            .parent_entries
            .iter()
            .position(|(_, path, _)| *path == nav.current_dir);
        let parent_scroll = parent_active
            .map(|idx| idx.saturating_sub(body_h / 2))
            .unwrap_or(0);
        for row_idx in 0..body_h {
            let y = rect.y + 1 + row_idx as u16;
            let left = if parent_w > 0 {
                let p_idx = parent_scroll + row_idx;
                let col = if let Some(entry) = nav.parent_entries.get(p_idx) {
                    hits.nav_parent_rows.push((y, p_idx));
                    let is_cur = Some(p_idx) == parent_active;
                    NavigatorEntryFormat(entry).format_entry(parent_w, is_cur, false, theme)
                } else {
                    theme.header_row("", parent_w)
                };
                format!("{col}{sep}")
            } else {
                String::new()
            };
            let vis_idx = scroll + row_idx;
            let center = if let Some(&entry_idx) = visible.get(vis_idx)
                && let Some(entry) = nav.entries.get(entry_idx)
            {
                hits.nav_center_rows.push((y, vis_idx));
                let selected = vis_idx == nav.selected;
                NavigatorEntryFormat(entry).format_entry(center_w, selected, true, theme)
            } else if row_idx == 0 && visible.is_empty() {
                theme.header_row(&format!(" {}", theme.muted("(empty)")), center_w)
            } else {
                theme.header_row("", center_w)
            };
            let right = if let Some(line) = nav.preview_lines.get(row_idx) {
                let styled = if nav.preview_is_dir && line.ends_with('/') {
                    format!(" {}", theme.primary(line))
                } else {
                    format!(" {}", theme.muted(line))
                };
                theme.header_row(&styled, preview_w)
            } else {
                theme.header_row("", preview_w)
            };
            let right_x = rect.x + rect.w.saturating_sub(1);
            let _ = write!(
                self.out,
                "\x1b[{y};{}H{}{left}{center}{sep}{right}\x1b[{y};{right_x}H{}",
                rect.x,
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
    }
}
