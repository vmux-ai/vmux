use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::{PaneView, Rect};

use super::SanitizedTerminalText;

pub(super) struct StatusBarCanvas<'a> {
    pub(super) out: &'a mut String,
    pub(super) theme: Theme,
}

impl StatusBarCanvas<'_> {
    pub(super) fn draw(
        self,
        rect: Rect,
        ui: &LayoutUiState,
        panes: &[PaneView],
        leader: bool,
        synchronized: bool,
    ) {
        let out = self.out;
        let theme = self.theme;
        let p = theme.palette();
        let width = usize::from(rect.w);
        let active_space = SanitizedTerminalText(
            ui.side_sheet
                .as_ref()
                .and_then(|sheet| sheet.active_space.as_ref())
                .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
                .map(|space| space.name.as_str())
                .unwrap_or("vmux"),
        )
        .clean();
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
            let clean_label = SanitizedTerminalText(raw_label).clean();
            let display_label = if clean_label.starts_with('/')
                || clean_label.contains("/tmp/")
                || clean_label.contains("/private/tmp/")
                || clean_label.contains("/var/folders/")
            {
                Theme::short_title(&clean_label, width.saturating_sub(24))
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
        let badge =
            super::tree_picker::TabBarBadges::status_badge(pane_idx, pane_count, synchronized);
        let line = theme.status_bar_row(mode_bg, &mode_label, &mid_text, &badge, width);
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }
}
