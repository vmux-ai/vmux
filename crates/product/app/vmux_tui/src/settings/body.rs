use std::fmt::Write as _;

use vmux_setting::state::SettingsUiState;

use crate::render::HitMap;
use crate::theme::{
    AnsiBold, AnsiFgBg, AnsiMuted, AnsiPrimary, DisplayWidth, FittedTitle, HeaderRow, Rgb,
    SurfaceRow, Theme,
};
use crate::world::Rect;

use super::badge::SettingsBadgeCanvas;
use super::format::SettingsFormat;
use super::{FocusColumn, SettingsModal, SettingsRow};

pub(super) struct SettingsBodyCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
    pub(super) modal: &'a SettingsModal,
    pub(super) rect: Rect,
    pub(super) side_w: usize,
    pub(super) field_w: usize,
    pub(super) body_h: usize,
    pub(super) state: &'a SettingsUiState,
    pub(super) rows: &'a [SettingsRow],
    pub(super) active_section: usize,
    pub(super) active_row: usize,
    pub(super) scroll: usize,
    pub(super) hits: &'a mut HitMap,
}

impl From<SettingsBodyCanvas<'_>> for () {
    fn from(canvas: SettingsBodyCanvas<'_>) -> Self {
        let theme = canvas.theme;
        let p = theme.palette;
        let fg_bold = |rgb: Rgb, text: &str| {
            if theme.color {
                format!("\x1b[1;38;2;{};{};{}m{text}\x1b[0m", rgb.0, rgb.1, rgb.2)
            } else {
                text.to_owned()
            }
        };
        let side_sep = String::from(AnsiFgBg(theme, p.muted, p.header, "│"));
        let border = String::from(AnsiFgBg(theme, p.primary, p.header, "│"));
        let right_x = canvas.rect.x + canvas.rect.w.saturating_sub(1);
        for idx in 0..canvas.body_h {
            let y = canvas.rect.y + 1 + idx as u16;
            let left = if canvas.side_w == 0 {
                String::new()
            } else if let Some(section) = canvas.state.sections.get(idx) {
                canvas.hits.settings_section_rows.push((y, idx));
                let selected = idx == canvas.active_section;
                let name =
                    String::from(FittedTitle(&section.title, canvas.side_w.saturating_sub(3)));
                let text = if selected {
                    format!(
                        "{} {}",
                        String::from(AnsiPrimary(theme, "▍")),
                        String::from(AnsiBold(theme, &name))
                    )
                } else {
                    format!("  {}", String::from(AnsiMuted(theme, &name)))
                };
                let col = if selected && canvas.modal.focus == FocusColumn::Sections {
                    String::from(SurfaceRow(theme, &text, canvas.side_w))
                } else {
                    String::from(HeaderRow(theme, &text, canvas.side_w))
                };
                format!("{col}{side_sep}")
            } else {
                format!(
                    "{}{side_sep}",
                    String::from(HeaderRow(theme, "", canvas.side_w))
                )
            };
            let row_idx = canvas.scroll + idx;
            let right = if let Some(row) = canvas.rows.get(row_idx) {
                if bool::from(row) {
                    canvas.hits.settings_field_rows.push((y, row_idx));
                }
                let selected =
                    row_idx == canvas.active_row && canvas.modal.focus == FocusColumn::Fields;
                let width = canvas.field_w;
                let raw = if let SettingsRow::Heading { label } = row {
                    format!("  {}", fg_bold(p.primary, label))
                } else {
                    let adjusting = selected && canvas.modal.adjusting;
                    let cursor = if adjusting {
                        fg_bold(p.gold, "◆")
                    } else if selected {
                        String::from(AnsiPrimary(theme, "›"))
                    } else {
                        " ".into()
                    };
                    let left_prefix = format!(" {cursor} {}", <&str>::from(row));
                    let label_budget = (width * 36 / 100)
                        .clamp(10, 24)
                        .min(width.saturating_sub(6));
                    let left_w = DisplayWidth::from(&left_prefix).0.min(label_budget);
                    let right_budget = width.saturating_sub(left_w + 3).max(4);
                    let badge = String::from(SettingsBadgeCanvas {
                        theme,
                        modal: canvas.modal,
                        row,
                        budget: right_budget,
                        adjusting,
                    });
                    String::from(SettingsFormat {
                        theme,
                        left: left_prefix.as_str(),
                        right: badge.as_str(),
                        label_budget,
                        width,
                        selected,
                    })
                };
                if selected {
                    String::from(SurfaceRow(theme, &raw, width))
                } else {
                    String::from(HeaderRow(theme, &raw, width))
                }
            } else {
                String::from(HeaderRow(theme, "", canvas.field_w))
            };
            let _ = write!(
                canvas.out,
                "\x1b[{y};{}H{border}{left}{right}\x1b[{y};{right_x}H{border}",
                canvas.rect.x
            );
        }
    }
}
