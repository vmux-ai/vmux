use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::{FocusColumn, SettingsModal, SettingsRow};

impl SettingsModal {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_body(
        &self,
        out: &mut String,
        rect: Rect,
        side_w: usize,
        field_w: usize,
        body_h: usize,
        state: &SettingsUiState,
        active_section: usize,
        rows: &[SettingsRow],
        active_row: usize,
        scroll: usize,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        let p = theme.palette();
        for idx in 0..body_h {
            let y = rect.y + 1 + idx as u16;
            let left = if side_w > 0 {
                if let Some(section) = state.sections.get(idx) {
                    hits.settings_section_rows.push((y, idx));
                    let selected = idx == active_section;
                    let focused = selected && self.focus == FocusColumn::Sections;
                    let name = Theme::fit_title(&section.title, side_w.saturating_sub(3));
                    let text = if selected {
                        format!("{} {}", theme.primary("▍"), theme.bold(&name))
                    } else {
                        format!("  {}", theme.muted(&name))
                    };
                    let col = if focused {
                        theme.surface_row(&text, side_w)
                    } else {
                        theme.header_row(&text, side_w)
                    };
                    format!("{col}{}", theme.fg_bg(p.muted, p.header, "│"))
                } else {
                    format!(
                        "{}{}",
                        theme.header_row("", side_w),
                        theme.fg_bg(p.muted, p.header, "│")
                    )
                }
            } else {
                String::new()
            };
            let row_idx = scroll + idx;
            let right = if let Some(row) = rows.get(row_idx) {
                if row.is_selectable() {
                    hits.settings_field_rows.push((y, row_idx));
                }
                let selected = row_idx == active_row && self.focus == FocusColumn::Fields;
                self.format_row(row, field_w, selected, theme)
            } else {
                theme.header_row("", field_w)
            };
            let right_x = rect.x + rect.w.saturating_sub(1);
            let _ = write!(
                out,
                "\x1b[{y};{}H{}{left}{right}\x1b[{y};{right_x}H{}",
                rect.x,
                theme.fg_bg(p.primary, p.header, "│"),
                theme.fg_bg(p.primary, p.header, "│")
            );
        }
    }

    fn format_row(&self, row: &SettingsRow, width: usize, selected: bool, theme: Theme) -> String {
        let p = theme.palette();
        let raw = if let SettingsRow::Heading { label } = row {
            format!("  {}", theme.fg_bold(p.primary, label))
        } else {
            let adjusting = selected && self.adjusting;
            let cursor = if adjusting {
                theme.fg_bold(p.gold, "◆")
            } else if selected {
                theme.primary("›")
            } else {
                " ".into()
            };
            let label = Self::row_label(row);
            let left_prefix = format!(" {cursor} {label}");
            let label_budget = (width * 36 / 100)
                .clamp(10, 24)
                .min(width.saturating_sub(6));
            let left_w = Theme::display_width(&left_prefix).min(label_budget);
            let right_budget = width.saturating_sub(left_w + 3).max(4);
            let badge = self.row_badge(row, right_budget, adjusting, theme);
            Self::split_line(&left_prefix, &badge, label_budget, width, theme, selected)
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }
}
