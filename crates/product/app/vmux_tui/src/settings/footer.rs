use std::fmt::Write as _;

use crate::theme::{AnsiFgBg, AnsiMuted, HeaderRow, Theme};
use crate::world::Rect;

use super::{SettingsModal, SettingsRow};

pub(super) struct SettingsFooterCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
    pub(super) modal: &'a SettingsModal,
    pub(super) rect: Rect,
    pub(super) inner_w: usize,
    pub(super) rows: &'a [SettingsRow],
    pub(super) active_row: usize,
}

impl From<SettingsFooterCanvas<'_>> for () {
    fn from(canvas: SettingsFooterCanvas<'_>) -> Self {
        let theme = canvas.theme;
        let rect = canvas.rect;
        let p = theme.palette;
        let hint_y = rect.y + rect.h.saturating_sub(3);
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let right_x = rect.x + rect.w.saturating_sub(1);
        let hint = if canvas.modal.searching {
            "Type to filter sections · Enter done · Esc clear"
        } else if canvas.modal.editing.is_some() {
            "Editing · Enter save · Ctrl+u clear · Esc cancel"
        } else if canvas.modal.adjusting {
            if matches!(
                canvas.rows.get(canvas.active_row),
                Some(SettingsRow::Number { .. })
            ) {
                "Adjusting · ←→/hl step · 0-9 type · Enter/Esc done"
            } else {
                "Adjusting · ←→/hl change · Enter/Esc done"
            }
        } else {
            canvas
                .rows
                .get(canvas.active_row)
                .and_then(|row| match row {
                    SettingsRow::Toggle { hint, .. }
                    | SettingsRow::Select { hint, .. }
                    | SettingsRow::ColorScheme { hint, .. }
                    | SettingsRow::Number { hint, .. }
                    | SettingsRow::Text { hint, .. }
                    | SettingsRow::ReadOnly { hint, .. } => hint.as_deref(),
                    SettingsRow::Heading { .. } | SettingsRow::Binding { .. } => None,
                })
                .unwrap_or("Changes apply live and sync with Vmux Desktop settings")
        };
        let hint_line = String::from(HeaderRow(
            theme,
            &format!(" {}", String::from(AnsiMuted(theme, hint))),
            canvas.inner_w,
        ));
        let help_line = String::from(HeaderRow(
            theme,
            &String::from(AnsiMuted(
                theme,
                " Tab/hl pane · ↑↓/jk move · ↵ edit · e type · / search · esc close",
            )),
            canvas.inner_w,
        ));
        let _ = write!(
            canvas.out,
            "\x1b[{hint_y};{}H{}{hint_line}\x1b[{hint_y};{right_x}H{}",
            rect.x,
            String::from(AnsiFgBg(theme, p.primary, p.header, "│")),
            String::from(AnsiFgBg(theme, p.primary, p.header, "│"))
        );
        let _ = write!(
            canvas.out,
            "\x1b[{help_y};{}H{}{help_line}\x1b[{help_y};{right_x}H{}",
            rect.x,
            String::from(AnsiFgBg(theme, p.primary, p.header, "│")),
            String::from(AnsiFgBg(theme, p.primary, p.header, "│"))
        );
        let _ = write!(
            canvas.out,
            "\x1b[{bottom_y};{}H{}",
            rect.x,
            String::from(AnsiFgBg(
                theme,
                p.primary,
                p.header,
                &format!("╰{}╯", "─".repeat(canvas.inner_w))
            ))
        );
    }
}
