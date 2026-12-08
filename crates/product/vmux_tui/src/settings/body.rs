use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::{FocusColumn, SettingsRenderer, SettingsRow};

impl SettingsRenderer<'_> {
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
                    let focused = selected && self.0.focus == FocusColumn::Sections;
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
                let selected = row_idx == active_row && self.0.focus == FocusColumn::Fields;
                row.format_line(self, field_w, selected, theme)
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
}

impl SettingsRow {
    fn format_line(
        &self,
        renderer: &SettingsRenderer<'_>,
        width: usize,
        selected: bool,
        theme: Theme,
    ) -> String {
        let p = theme.palette();
        let raw = if let SettingsRow::Heading { label } = self {
            format!("  {}", theme.fg_bold(p.primary, label))
        } else {
            let adjusting = selected && renderer.0.adjusting;
            let cursor = if adjusting {
                theme.fg_bold(p.gold, "◆")
            } else if selected {
                theme.primary("›")
            } else {
                " ".into()
            };
            let label = SettingsRenderer::row_label(self);
            let left_prefix = format!(" {cursor} {label}");
            let label_budget = (width * 36 / 100)
                .clamp(10, 24)
                .min(width.saturating_sub(6));
            let left_w = Theme::display_width(&left_prefix).min(label_budget);
            let right_budget = width.saturating_sub(left_w + 3).max(4);
            let badge = renderer.row_badge(self, right_budget, adjusting, theme);
            SettingsRenderer::split_line(&left_prefix, &badge, label_budget, width, theme, selected)
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }
}
