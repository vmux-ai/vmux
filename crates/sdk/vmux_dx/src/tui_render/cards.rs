use vmux_tui_dom::{Rgb, Theme};

use super::TerminalMode;

impl TerminalMode {
    pub(crate) fn pane_box(
        self,
        title: &str,
        badge: &str,
        focused: bool,
        width: usize,
        height: usize,
        rows: &[String],
    ) -> Vec<String> {
        self.theme()
            .pane_box_rows(title, badge, focused, width, height, rows)
    }

    pub(crate) fn card(self, title: &str, title_rgb: Rgb, lines: &[String]) -> String {
        let theme = self.theme();
        let total = self.card_width();
        let inner = total.saturating_sub(4);
        let title_plain = format!(" {title} ");
        let fill = total.saturating_sub(3 + Theme::display_width(&title_plain));
        let mut out = String::new();
        out.push_str(&theme.muted("╭─"));
        out.push_str(&theme.fg_bold(title_rgb, &title_plain));
        out.push_str(&theme.muted(&format!("{}╮\n", "─".repeat(fill))));
        for line in lines {
            let trimmed = Theme::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Theme::display_width(&trimmed));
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
        let theme = self.theme();
        format!(
            "  {}  {}",
            theme.muted(&format!("{label:<8}")),
            theme.text(value)
        )
    }
}
