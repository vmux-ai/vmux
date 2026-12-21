use std::fmt::Write as _;

use vmux_layout::event::TabStripRow;
use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::Rect;

use super::{HitMap, SanitizedTerminalText};

struct TabAlertLabel<'a>(&'a TabStripRow);

impl TabAlertLabel<'_> {
    fn format(self, index: usize) -> (String, bool) {
        let clean = SanitizedTerminalText(&self.0.display_title).clean();
        let short = Theme::short_title(&clean, 22);
        let mut flags = String::new();
        if !self.0.tab.is_active {
            if self.0.tab.has_bell_unseen {
                flags.push('!');
            }
            if self.0.tab.has_activity_unseen {
                flags.push('#');
            }
            if self.0.tab.has_silence_unseen {
                flags.push('~');
            }
        }
        let has_alert = !flags.is_empty();
        let label = if has_alert {
            format!(" {} {short} {flags} ", index + 1)
        } else {
            format!(" {} {short} ", index + 1)
        };
        (label, has_alert)
    }
}

pub(super) struct TabBarCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

impl TabBarCanvas<'_> {
    pub(super) fn draw_tab_bar(
        self,
        rect: Rect,
        ui: &LayoutUiState,
        zoomed: bool,
        synchronized: bool,
        hits: &mut HitMap,
    ) {
        let theme = self.theme;
        hits.tab_row = Some(rect.y);
        let p = theme.palette();
        let width = usize::from(rect.w);
        let mut cursor_x = rect.x;
        let mut parts = Vec::new();
        if let Some(strip) = &ui.tab_strip {
            for (index, row) in strip.tabs.iter().enumerate() {
                let (label, has_alert) = TabAlertLabel(row).format(index);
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
                    let styled = if has_alert {
                        theme.fg_bg_bold(p.gold, p.header, &label)
                    } else {
                        theme.fg_bg(p.muted, p.header, &label)
                    };
                    parts.push(styled);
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
        let _ = write!(self.out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }

    pub(super) fn draw_leader_overlay(self, cols: u16, rows: u16) {
        let theme = self.theme;
        let text = format!(
            " {}  {}",
            theme.fg_bold(theme.palette().gold, "leader"),
            theme.text(", settings · e files · %/\" split · ! break · Space layout · q panes · w tree · f find · s spaces · z zoom · d detach")
        );
        let line = theme.header_row(&text, usize::from(cols));
        let _ = write!(self.out, "\x1b[{rows};1H{line}");
    }
}
