use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::Rect;

use super::{FrameRenderer, HitMap, SanitizedTerminalText};

impl FrameRenderer<'_> {
    pub(super) fn draw_tab_bar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        zoomed: bool,
        synchronized: bool,
        theme: Theme,
        hits: &mut HitMap,
    ) {
        hits.tab_row = Some(rect.y);
        let p = theme.palette();
        let width = usize::from(rect.w);
        let mut cursor_x = rect.x;
        let mut parts = Vec::new();
        if let Some(strip) = &ui.tab_strip {
            for (index, row) in strip.tabs.iter().enumerate() {
                let clean_title = SanitizedTerminalText(&row.display_title).clean();
                let short = Theme::short_title(&clean_title, 22);
                let label = format!(" {} {short} ", index + 1);
                let w = Theme::display_width(&label) as u16;
                hits.tab_ranges
                    .push((cursor_x, cursor_x + w, row.tab.id.clone()));
                if row.tab.is_active {
                    parts.push(format!(
                        "{}{}",
                        theme.fg_bg_bold(p.fg, p.bg, &label),
                        theme.fg_bg(p.bg, p.header, "\u{e0b0}")
                    ));
                    cursor_x = cursor_x.saturating_add(w + 1);
                } else {
                    parts.push(theme.fg_bg(p.muted, p.header, &label));
                    cursor_x = cursor_x.saturating_add(w);
                }
            }
        }
        hits.new_tab_range = Some((cursor_x, cursor_x.saturating_add(3)));
        let zoom = super::tree_picker::TabBarBadges {
            zoomed,
            synchronized,
            theme,
        }
        .tab_suffix();
        let line = theme.header_row(
            &format!("{}{}{zoom}", parts.join(""), theme.muted(" + ")),
            width,
        );
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }

    pub(super) fn draw_leader_overlay(out: &mut String, cols: u16, rows: u16, theme: Theme) {
        let text = format!(
            " {}  {}",
            theme.fg_bold(theme.palette().gold, "leader"),
            theme.text(", settings · e files · %/\" split · ! break · Space layout · q panes · w tree · f find · s spaces · z zoom · d detach")
        );
        let line = theme.header_row(&text, usize::from(cols));
        let _ = write!(out, "\x1b[{rows};1H{line}");
    }
}
