use std::fmt::Write as _;

use crate::navigator::{FileNavigator, NavigatorMode};
use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::input::DirRow;

impl FileNavigator {
    pub fn draw(&self, out: &mut String, ws: Rect, theme: Theme, hits: &mut HitMap) {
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
        let visible = self.visible_indices();
        let scroll = self.effective_scroll(body_h, visible.len());
        self.draw_header(out, rect, inner_w, theme);
        self.draw_columns(
            out,
            rect,
            (parent_w, center_w, preview_w),
            body_h,
            &visible,
            scroll,
            theme,
            hits,
        );
        self.draw_footer(out, rect, inner_w, visible.len(), theme);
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
        let mut scroll = self.scroll.min(total.saturating_sub(body_h));
        if self.selected < scroll {
            scroll = self.selected;
        } else if self.selected >= scroll + body_h {
            scroll = self.selected + 1 - body_h;
        }
        scroll
    }

    fn draw_header(&self, out: &mut String, rect: Rect, inner_w: usize, theme: Theme) {
        let p = theme.palette();
        let mode_label = match &self.mode {
            NavigatorMode::Explore => "Files",
            NavigatorMode::PickProject => "Add Project",
            NavigatorMode::PickSettingPath { .. } => "Select Path",
        };
        let filter_tag = if self.filtering {
            format!(" /{}_", self.filter)
        } else if !self.filter.is_empty() {
            format!(" /{}", self.filter)
        } else {
            String::new()
        };
        let right = " Esc close ";
        let path_budget = inner_w
            .saturating_sub(mode_label.len() + filter_tag.len() + right.len() + 8)
            .max(8);
        let dir_text = Theme::fit_title(&self.current_dir.to_string_lossy(), path_budget);
        let title = format!(" ⌕ {mode_label} · {dir_text}{filter_tag} ");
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

    #[allow(clippy::too_many_arguments)]
    fn draw_columns(
        &self,
        out: &mut String,
        rect: Rect,
        widths: (usize, usize, usize),
        body_h: usize,
        visible: &[usize],
        scroll: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let (parent_w, center_w, preview_w) = widths;
        let p = theme.palette();
        let sep = theme.fg_bg(p.muted, p.header, "│");
        let parent_active = self
            .parent_entries
            .iter()
            .position(|(_, path, _)| *path == self.current_dir);
        let parent_scroll = parent_active
            .map(|idx| idx.saturating_sub(body_h / 2))
            .unwrap_or(0);
        for row_idx in 0..body_h {
            let y = rect.y + 1 + row_idx as u16;
            let left = if parent_w > 0 {
                let p_idx = parent_scroll + row_idx;
                let col = if let Some(entry) = self.parent_entries.get(p_idx) {
                    hits.nav_parent_rows.push((y, p_idx));
                    let is_cur = Some(p_idx) == parent_active;
                    Self::format_entry(entry, parent_w, is_cur, false, theme)
                } else {
                    theme.header_row("", parent_w)
                };
                format!("{col}{sep}")
            } else {
                String::new()
            };
            let vis_idx = scroll + row_idx;
            let center = if let Some(&entry_idx) = visible.get(vis_idx)
                && let Some(entry) = self.entries.get(entry_idx)
            {
                hits.nav_center_rows.push((y, vis_idx));
                let selected = vis_idx == self.selected;
                Self::format_entry(entry, center_w, selected, true, theme)
            } else if row_idx == 0 && visible.is_empty() {
                theme.header_row(&format!(" {}", theme.muted("(empty)")), center_w)
            } else {
                theme.header_row("", center_w)
            };
            let right = if let Some(line) = self.preview_lines.get(row_idx) {
                let styled = if self.preview_is_dir && line.ends_with('/') {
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
                out,
                "\x1b[{y};{}H{}{left}{center}{sep}{right}\x1b[{y};{right_x}H{}",
                rect.x,
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
    }

    fn format_entry(
        entry: &DirRow,
        width: usize,
        selected: bool,
        show_cursor: bool,
        theme: Theme,
    ) -> String {
        let (entry_name, _, is_dir) = entry;
        let suffix = if *is_dir { "/" } else { "" };
        let name =
            Theme::truncate_ellipsis(&format!("{entry_name}{suffix}"), width.saturating_sub(3));
        let styled = if *is_dir {
            if selected {
                theme.fg_bold(theme.palette().primary, &name)
            } else {
                theme.primary(&name)
            }
        } else if selected {
            theme.bold(&name)
        } else {
            theme.text(&name)
        };
        let raw = if selected && show_cursor {
            format!("{} {styled}", theme.primary("▍"))
        } else {
            format!("  {styled}")
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }

    fn draw_footer(
        &self,
        out: &mut String,
        rect: Rect,
        inner_w: usize,
        total: usize,
        theme: Theme,
    ) {
        let p = theme.palette();
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let pos = if total == 0 {
            "0/0".to_owned()
        } else {
            format!("{}/{total}", self.selected + 1)
        };
        let hidden = if self.show_hidden { "on" } else { "off" };
        let help = if self.filtering {
            "Type to filter · Enter apply · Esc clear".to_owned()
        } else {
            match &self.mode {
                NavigatorMode::Explore => {
                    format!(
                        " hjkl/↑↓ move · ↵ open · c cd · p project · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
                NavigatorMode::PickProject => {
                    format!(
                        " hjkl/↑↓ move · ↵ open · Space/s add project · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
                NavigatorMode::PickSettingPath { .. } => {
                    format!(
                        " hjkl/↑↓ move · ↵ open/pick · Space/s pick dir · . hidden({hidden}) · ~ home · / filter · {pos}"
                    )
                }
            }
        };
        let right_x = rect.x + rect.w.saturating_sub(1);
        let help_line = theme.header_row(&theme.muted(&help), inner_w);
        let _ = write!(
            out,
            "\x1b[{help_y};{}H{}{help_line}\x1b[{help_y};{right_x}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, "│"),
            theme.fg_bg(p.primary, p.header, "│")
        );
        let _ = write!(
            out,
            "\x1b[{bottom_y};{}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, &format!("╰{}╯", "─".repeat(inner_w)))
        );
    }
}
