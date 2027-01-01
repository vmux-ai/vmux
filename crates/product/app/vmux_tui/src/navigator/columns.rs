use std::fmt::Write as _;

use crate::render::HitMap;
use crate::theme::{AnsiFgBg, AnsiMuted, AnsiPrimary, HeaderRow, Theme};
use crate::world::Rect;

use super::FileNavigator;
use super::footer::NavigatorEntryFormat;

pub(super) struct NavigatorColumnCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) rect: Rect,
    pub(super) theme: Theme,
    pub(super) nav: &'a FileNavigator,
    pub(super) widths: (usize, usize, usize),
    pub(super) body_h: usize,
    pub(super) visible: &'a [usize],
    pub(super) scroll: usize,
    pub(super) hits: &'a mut HitMap,
}

impl From<NavigatorColumnCanvas<'_>> for () {
    fn from(canvas: NavigatorColumnCanvas<'_>) -> Self {
        let (parent_w, center_w, preview_w) = canvas.widths;
        let theme = canvas.theme;
        let rect = canvas.rect;
        let nav = canvas.nav;
        let p = theme.palette;
        let sep = String::from(AnsiFgBg(theme, p.muted, p.header, "│"));
        let parent_active = nav
            .parent_entries
            .iter()
            .position(|(_, path, _)| *path == nav.current_dir);
        let parent_scroll = parent_active
            .map(|idx| idx.saturating_sub(canvas.body_h / 2))
            .unwrap_or(0);
        for row_idx in 0..canvas.body_h {
            let y = rect.y + 1 + row_idx as u16;
            let left = if parent_w > 0 {
                let p_idx = parent_scroll + row_idx;
                let col = if let Some(entry) = nav.parent_entries.get(p_idx) {
                    canvas.hits.nav_parent_rows.push((y, p_idx));
                    let is_cur = Some(p_idx) == parent_active;
                    String::from(NavigatorEntryFormat {
                        entry,
                        width: parent_w,
                        selected: is_cur,
                        show_cursor: false,
                        theme,
                    })
                } else {
                    String::from(HeaderRow(theme, "", parent_w))
                };
                format!("{col}{sep}")
            } else {
                String::new()
            };
            let vis_idx = canvas.scroll + row_idx;
            let center = if let Some(&entry_idx) = canvas.visible.get(vis_idx)
                && let Some(entry) = nav.entries.get(entry_idx)
            {
                canvas.hits.nav_center_rows.push((y, vis_idx));
                let selected = vis_idx == nav.selected;
                String::from(NavigatorEntryFormat {
                    entry,
                    width: center_w,
                    selected,
                    show_cursor: true,
                    theme,
                })
            } else if row_idx == 0 && canvas.visible.is_empty() {
                String::from(HeaderRow(
                    theme,
                    &format!(" {}", String::from(AnsiMuted(theme, "(empty)"))),
                    center_w,
                ))
            } else {
                String::from(HeaderRow(theme, "", center_w))
            };
            let right = if let Some(line) = nav.preview_lines.get(row_idx) {
                let styled = if nav.preview_is_dir && line.ends_with('/') {
                    format!(" {}", String::from(AnsiPrimary(theme, line)))
                } else {
                    format!(" {}", String::from(AnsiMuted(theme, line)))
                };
                String::from(HeaderRow(theme, &styled, preview_w))
            } else {
                String::from(HeaderRow(theme, "", preview_w))
            };
            let right_x = rect.x + rect.w.saturating_sub(1);
            let _ = write!(
                canvas.out,
                "\x1b[{y};{}H{}{left}{center}{sep}{right}\x1b[{y};{right_x}H{}",
                rect.x,
                String::from(AnsiFgBg(theme, p.primary, p.header, "│")),
                String::from(AnsiFgBg(theme, p.primary, p.header, "│"))
            );
        }
    }
}
