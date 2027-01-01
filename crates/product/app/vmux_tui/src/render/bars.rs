use std::fmt::Write as _;

use vmux_shell::event::TabStripRow;
use vmux_shell::state::LayoutUiState;

use crate::theme::{
    AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiText, DisplayWidth, HeaderRow, ShortTitle, Theme,
};
use crate::world::Rect;

use super::tree_picker::TabBarBadges;
use super::{HitMap, SanitizedTerminalText};

struct TabAlertLabel {
    label: String,
    has_alert: bool,
}

impl From<(usize, &TabStripRow)> for TabAlertLabel {
    fn from((index, row): (usize, &TabStripRow)) -> Self {
        let clean = String::from(SanitizedTerminalText(&row.display_title));
        let short = String::from(ShortTitle(&clean, 22));
        let mut flags = String::new();
        if !row.tab.is_active {
            if row.tab.has_bell_unseen {
                flags.push('!');
            }
            if row.tab.has_activity_unseen {
                flags.push('#');
            }
            if row.tab.has_silence_unseen {
                flags.push('~');
            }
        }
        let has_alert = !flags.is_empty();
        let label = if has_alert {
            format!(" {} {short} {flags} ", index + 1)
        } else {
            format!(" {} {short} ", index + 1)
        };
        Self { label, has_alert }
    }
}

#[derive(Clone, Copy)]
pub(super) struct TabBarPainted;

impl
    From<(
        &mut String,
        Theme,
        Rect,
        &LayoutUiState,
        bool,
        bool,
        &mut HitMap,
    )> for TabBarPainted
{
    fn from(
        (out, theme, rect, ui, zoomed, synchronized, hits): (
            &mut String,
            Theme,
            Rect,
            &LayoutUiState,
            bool,
            bool,
            &mut HitMap,
        ),
    ) -> Self {
        hits.tab_row = Some(rect.y);
        let p = theme.palette;
        let width = usize::from(rect.w);
        let mut cursor_x = rect.x;
        let mut parts = Vec::new();
        if let Some(strip) = &ui.tab_strip {
            for (index, row) in strip.tabs.iter().enumerate() {
                let TabAlertLabel { label, has_alert } = TabAlertLabel::from((index, row));
                let w = DisplayWidth::from(&label).0 as u16;
                hits.tab_ranges
                    .push((cursor_x, cursor_x + w, row.tab.id.clone()));
                if row.tab.is_active {
                    parts.push(format!(
                        "{}{}",
                        String::from(AnsiFgBgBold(theme, p.fg, p.bg, &label)),
                        String::from(AnsiFgBg(theme, p.bg, p.header, "\u{e0b0}"))
                    ));
                    cursor_x = cursor_x.saturating_add(w + 1);
                } else {
                    let styled = if has_alert {
                        String::from(AnsiFgBgBold(theme, p.gold, p.header, &label))
                    } else {
                        String::from(AnsiFgBg(theme, p.muted, p.header, &label))
                    };
                    parts.push(styled);
                    cursor_x = cursor_x.saturating_add(w);
                }
            }
        }
        hits.new_tab_range = Some((cursor_x, cursor_x.saturating_add(3)));
        let zoom = String::from(TabBarBadges {
            zoomed,
            synchronized,
            theme,
        });
        let line = String::from(HeaderRow(
            theme,
            &format!(
                "{}{}{zoom}",
                parts.join(""),
                String::from(AnsiMuted(theme, " + "))
            ),
            width,
        ));
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
        Self
    }
}

#[derive(Clone, Copy)]
pub(super) struct LeaderOverlay {
    pub(super) theme: Theme,
    pub(super) cols: u16,
    pub(super) rows: u16,
}

impl From<LeaderOverlay> for String {
    fn from(overlay: LeaderOverlay) -> Self {
        let theme = overlay.theme;
        let leader = if theme.color {
            let rgb = theme.palette.gold;
            format!("\x1b[1;38;2;{};{};{}mleader\x1b[0m", rgb.0, rgb.1, rgb.2)
        } else {
            "leader".to_owned()
        };
        let text = format!(
            " {leader}  {}",
            String::from(AnsiText(
                theme,
                ", settings · e files · %/\" split · ! break · Space layout · q panes · w tree · f find · s spaces · z zoom · d detach"
            ))
        );
        let line = String::from(HeaderRow(theme, &text, usize::from(overlay.cols)));
        format!("\x1b[{};1H{line}", overlay.rows)
    }
}
