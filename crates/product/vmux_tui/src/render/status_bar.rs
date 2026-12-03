use std::fmt::Write as _;

use vmux_layout::state::LayoutUiState;

use crate::theme::Theme;
use crate::world::{PaneView, Rect};

use super::RenderedFrame;

impl RenderedFrame {
    pub(super) fn draw_status_bar(
        out: &mut String,
        rect: Rect,
        ui: &LayoutUiState,
        panes: &[PaneView],
        leader: bool,
        theme: Theme,
    ) {
        let p = theme.palette();
        let width = usize::from(rect.w);
        let active_space = ui
            .side_sheet
            .as_ref()
            .and_then(|sheet| sheet.active_space.as_ref())
            .or_else(|| ui.spaces.spaces.iter().find(|space| space.is_active))
            .map(|space| space.name.as_str())
            .unwrap_or("vmux");
        let (mode_bg, mode_label) = if leader {
            (p.gold, " LEADER ".to_owned())
        } else {
            (p.primary, format!(" ● {active_space} "))
        };
        let seg1 = format!(
            "{}{}",
            theme.fg_bg_bold(p.bg, mode_bg, &mode_label),
            theme.fg_bg(mode_bg, p.surface, "\u{e0b0}")
        );
        let mid_text = if leader {
            " , settings · e files · %/\" split · s space · z zoom · b zen · u bar · g gap · t theme · q quit "
                .to_owned()
        } else {
            let raw_url = panes
                .iter()
                .find(|pane| pane.focused)
                .map(|pane| pane.url.as_str())
                .unwrap_or("vmux://terminal/");
            format!(" {raw_url} ")
        };
        let seg2 = format!(
            "{}{}",
            theme.fg_bg(p.fg, p.surface, &mid_text),
            theme.fg_bg(p.surface, p.header, "\u{e0b0}")
        );
        let pane_count = panes.len().max(1);
        let pane_idx = panes
            .iter()
            .position(|pane| pane.focused)
            .map(|i| i + 1)
            .unwrap_or(1);
        let right = format!(
            "{}{}",
            theme.fg_bg(p.surface, p.header, "\u{e0b2}"),
            theme.fg_bg(p.fg, p.surface, &format!(" {pane_idx}/{pane_count} "))
        );
        let right_w = Theme::display_width(&right);
        let left_budget = width.saturating_sub(right_w);
        let left = Theme::truncate_ellipsis(&format!("{seg1}{seg2}"), left_budget);
        let pad = left_budget.saturating_sub(Theme::display_width(&left));
        let line = theme.header_row(&format!("{left}{}{right}", " ".repeat(pad)), width);
        let _ = write!(out, "\x1b[{};{}H{line}", rect.y, rect.x);
    }
}
