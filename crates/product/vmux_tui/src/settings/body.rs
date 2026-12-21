use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::Theme;
use crate::world::Rect;

use super::badge::SettingsBadgeCanvas;
use super::format::SettingsFormat;
use super::{FocusColumn, SettingsModal, SettingsRow};

pub(super) struct SettingsBodyCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

impl SettingsBodyCanvas<'_> {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        self,
        modal: &SettingsModal,
        rect: Rect,
        side_w: usize,
        field_w: usize,
        body_h: usize,
        state: &SettingsUiState,
        active_section: usize,
        rows: &[SettingsRow],
        active_row: usize,
        scroll: usize,
        hits: &mut HitMap,
    ) {
        let theme = self.theme;
        let p = theme.palette();
        let side_sep = theme.fg_bg(p.muted, p.header, "│");
        let border = theme.fg_bg(p.primary, p.header, "│");
        let right_x = rect.x + rect.w.saturating_sub(1);
        for idx in 0..body_h {
            let y = rect.y + 1 + idx as u16;
            let left = if side_w == 0 {
                String::new()
            } else if let Some(section) = state.sections.get(idx) {
                hits.settings_section_rows.push((y, idx));
                let selected = idx == active_section;
                let name = Theme::fit_title(&section.title, side_w.saturating_sub(3));
                let text = if selected {
                    format!("{} {}", theme.primary("▍"), theme.bold(&name))
                } else {
                    format!("  {}", theme.muted(&name))
                };
                let col = if selected && modal.focus == FocusColumn::Sections {
                    theme.surface_row(&text, side_w)
                } else {
                    theme.header_row(&text, side_w)
                };
                format!("{col}{side_sep}")
            } else {
                format!("{}{side_sep}", theme.header_row("", side_w))
            };
            let row_idx = scroll + idx;
            let right = if let Some(row) = rows.get(row_idx) {
                if row.is_selectable() {
                    hits.settings_field_rows.push((y, row_idx));
                }
                let selected = row_idx == active_row && modal.focus == FocusColumn::Fields;
                Self::format_line(row, modal, field_w, selected, theme)
            } else {
                theme.header_row("", field_w)
            };
            let _ = write!(
                self.out,
                "\x1b[{y};{}H{border}{left}{right}\x1b[{y};{right_x}H{border}",
                rect.x
            );
        }
    }

    fn format_line(
        row: &SettingsRow,
        modal: &SettingsModal,
        width: usize,
        selected: bool,
        theme: Theme,
    ) -> String {
        let p = theme.palette();
        let raw = if let SettingsRow::Heading { label } = row {
            format!("  {}", theme.fg_bold(p.primary, label))
        } else {
            let adjusting = selected && modal.adjusting;
            let cursor = if adjusting {
                theme.fg_bold(p.gold, "◆")
            } else if selected {
                theme.primary("›")
            } else {
                " ".into()
            };
            let label = SettingsFormat::row_label(row);
            let left_prefix = format!(" {cursor} {label}");
            let label_budget = (width * 36 / 100)
                .clamp(10, 24)
                .min(width.saturating_sub(6));
            let left_w = Theme::display_width(&left_prefix).min(label_budget);
            let right_budget = width.saturating_sub(left_w + 3).max(4);
            let badge =
                SettingsBadgeCanvas { theme }.row_badge(modal, row, right_budget, adjusting);
            SettingsFormat { theme }.split_line(&left_prefix, &badge, label_budget, width, selected)
        };
        if selected {
            theme.surface_row(&raw, width)
        } else {
            theme.header_row(&raw, width)
        }
    }
}
