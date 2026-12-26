use crate::tui_theme::{Rgb, TextMeasure, ThemePaneBox};

use super::{TerminalMode, TerminalModeOps};

#[derive(Clone, Copy)]
pub(crate) struct CardRenderer(pub(crate) TerminalMode);

impl CardRenderer {
    pub(crate) fn pane_box(
        self,
        title: &str,
        badge: &str,
        focused: bool,
        width: usize,
        height: usize,
        rows: &[String],
    ) -> Vec<String> {
        ThemePaneBox(TerminalModeOps(self.0).theme())
            .rows(title, badge, focused, width, height, rows)
    }

    pub(crate) fn card(self, title: &str, title_rgb: Rgb, lines: &[String]) -> String {
        let theme = TerminalModeOps(self.0).theme();
        let total = TerminalModeOps(self.0).card_width();
        let inner = total.saturating_sub(4);
        let title_plain = format!(" {title} ");
        let fill = total.saturating_sub(3 + TextMeasure(&title_plain).display_width());
        let mut out = String::new();
        out.push_str(&theme.muted("╭─"));
        out.push_str(&theme.fg_bold(title_rgb, &title_plain));
        out.push_str(&theme.muted(&format!("{}╮\n", "─".repeat(fill))));
        for line in lines {
            let trimmed = TextMeasure(line).truncate_ellipsis(inner);
            let pad = inner.saturating_sub(TextMeasure(&trimmed).display_width());
            out.push_str(&theme.muted("│"));
            out.push(' ');
            out.push_str(&trimmed);
            out.push_str(&" ".repeat(pad));
            out.push(' ');
            out.push_str(&theme.muted("│"));
            out.push('\n');
        }
        out.push_str(&theme.muted(&format!("╰{}╯\n", "─".repeat(total.saturating_sub(2)))));
        out
    }

    pub(super) fn kv(self, label: &str, value: &str) -> String {
        let theme = TerminalModeOps(self.0).theme();
        format!(
            "  {}  {}",
            theme.muted(&format!("{label:<8}")),
            theme.text(value)
        )
    }
}
