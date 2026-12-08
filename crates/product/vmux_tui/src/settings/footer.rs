use std::fmt::Write as _;

use crate::theme::Theme;
use crate::world::Rect;

use super::{SettingsRenderer, SettingsRow};

impl SettingsRenderer<'_> {
    pub(super) fn draw_frame_footer(
        &self,
        out: &mut String,
        rect: Rect,
        inner_w: usize,
        rows: &[SettingsRow],
        active_row: usize,
        theme: Theme,
    ) {
        let p = theme.palette();
        let hint_y = rect.y + rect.h.saturating_sub(3);
        let help_y = rect.y + rect.h.saturating_sub(2);
        let bottom_y = rect.y + rect.h.saturating_sub(1);
        let right_x = rect.x + rect.w.saturating_sub(1);
        let hint = if self.0.searching {
            "Type to filter sections · Enter done · Esc clear"
        } else if self.0.editing.is_some() {
            "Editing · Enter save · Ctrl+u clear · Esc cancel"
        } else if self.0.adjusting {
            if matches!(rows.get(active_row), Some(SettingsRow::Number { .. })) {
                "Adjusting · ←→/hl step · 0-9 type · Enter/Esc done"
            } else {
                "Adjusting · ←→/hl change · Enter/Esc done"
            }
        } else {
            rows.get(active_row)
                .and_then(SettingsRow::hint)
                .unwrap_or("Changes apply live and sync with Vmux Desktop settings")
        };
        let hint_line = theme.header_row(&format!(" {}", theme.muted(hint)), inner_w);
        let help_line = theme.header_row(
            &theme.muted(" Tab/hl pane · ↑↓/jk move · ↵ edit · e type · / search · esc close"),
            inner_w,
        );
        let _ = write!(
            out,
            "\x1b[{hint_y};{}H{}{hint_line}\x1b[{hint_y};{right_x}H{}",
            rect.x,
            theme.fg_bg(p.primary, p.header, "│"),
            theme.fg_bg(p.primary, p.header, "│")
        );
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
