use std::fmt::Write as _;

use vmux_shell::state::LayoutUiState;

use crate::theme::{
    AnsiFgBg, AnsiFgBgBold, DisplayWidth, HeaderRow, ShortTitle, Theme, TruncatedText,
};
use crate::world::{PaneView, Rect};

use super::SanitizedTerminalText;

pub(super) struct StatusBarCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
    pub(super) rect: Rect,
    pub(super) ui: &'a LayoutUiState,
    pub(super) panes: &'a [PaneView],
    pub(super) leader: bool,
    pub(super) synchronized: bool,
}

impl From<StatusBarCanvas<'_>> for () {
    fn from(canvas: StatusBarCanvas<'_>) -> Self {
        let StatusBarCanvas {
            out,
            theme,
            rect,
            ui,
            panes,
            leader,
            synchronized,
        } = canvas;
        let p = theme.palette;
        let width = usize::from(rect.w);
        let active_space = String::from(SanitizedTerminalText(
            ui.side_sheet
                .as_ref()
                .and_then(|sheet| sheet.active_space.as_ref())
                .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
                .map(|space| space.name.as_str())
                .unwrap_or("vmux"),
        ));
        let (mode_bg, mode_label) = if leader {
            (p.gold, " LEADER ".to_owned())
        } else {
            (p.primary, format!(" ● {active_space} "))
        };
        let mid_text = if leader {
            " , settings · %/\" split · ! break · Space layout · q panes · w tree · f find · s space · z zoom · d detach "
                .to_owned()
        } else {
            let focused = panes.iter().find(|pane| pane.focused);
            let raw_label = focused
                .map(|pane| {
                    if pane.url.starts_with("vmux://terminal/") && !pane.title.trim().is_empty() {
                        pane.title.as_str()
                    } else if !pane.url.is_empty() {
                        pane.url.as_str()
                    } else {
                        "Terminal"
                    }
                })
                .unwrap_or("Terminal");
            let clean_label = String::from(SanitizedTerminalText(raw_label));
            let display_label = if clean_label.starts_with('/')
                || clean_label.contains("/tmp/")
                || clean_label.contains("/private/tmp/")
                || clean_label.contains("/var/folders/")
            {
                String::from(ShortTitle(&clean_label, width.saturating_sub(24)))
            } else {
                clean_label
            };
            format!(" {display_label} ")
        };
        let pane_count = panes.len().max(1);
        let pane_idx = panes
            .iter()
            .position(|pane| pane.focused)
            .map(|i| i + 1)
            .unwrap_or(1);
        let badge = if synchronized {
            format!(" SYNC {pane_idx}/{pane_count} ")
        } else {
            format!(" {pane_idx}/{pane_count} ")
        };
        let seg1 = format!(
            "{}{}",
            String::from(AnsiFgBgBold(theme, p.bg, mode_bg, &mode_label)),
            String::from(AnsiFgBg(theme, mode_bg, p.surface, "\u{e0b0}"))
        );
        let seg2 = format!(
            "{}{}",
            String::from(AnsiFgBg(theme, p.fg, p.surface, &mid_text)),
            String::from(AnsiFgBg(theme, p.surface, p.header, "\u{e0b0}"))
        );
        let right = format!(
            "{}{}",
            String::from(AnsiFgBg(theme, p.surface, p.header, "\u{e0b2}")),
            String::from(AnsiFgBg(theme, p.fg, p.surface, &badge))
        );
        let left_budget = width.saturating_sub(DisplayWidth::from(&right).0);
        let left = String::from(TruncatedText(&format!("{seg1}{seg2}"), left_budget));
        let pad = left_budget.saturating_sub(DisplayWidth::from(&left).0);
        let line = String::from(HeaderRow(
            theme,
            &format!("{left}{}{right}", " ".repeat(pad)),
            width,
        ));
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }
}
