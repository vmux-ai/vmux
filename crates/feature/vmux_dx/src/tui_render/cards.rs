use vmux_tui::{Rgb, Theme};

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
        let theme = self.theme();
        let w = width.max(18);
        let inner = w.saturating_sub(2);
        let p = theme.palette();
        let border_rgb = if focused { p.primary } else { p.muted };
        let title_styled = if focused {
            theme.fg_bold(p.fg, title)
        } else {
            theme.muted(title)
        };
        let badge_styled = if focused {
            theme.fg(p.primary, badge)
        } else {
            theme.muted(badge)
        };
        let header_content = if badge.is_empty() {
            format!(" {title_styled} ")
        } else {
            format!(" {badge_styled} {title_styled} ")
        };
        let header_w = Theme::display_width(&header_content);
        let fill = w.saturating_sub(3 + header_w);
        let top = format!(
            "{}{header_content}{}",
            theme.fg(border_rgb, "╭─"),
            theme.fg(border_rgb, &format!("{}╮", "─".repeat(fill)))
        );
        let body_rows = height.saturating_sub(2);
        let mut out = Vec::with_capacity(height);
        out.push(top);
        for index in 0..body_rows {
            let line = rows.get(index).map(String::as_str).unwrap_or("");
            let fitted = Theme::truncate_ellipsis(line, inner);
            let pad = inner.saturating_sub(Theme::display_width(&fitted));
            out.push(format!(
                "{}{fitted}{}{}",
                theme.fg(border_rgb, "│"),
                " ".repeat(pad),
                theme.fg(border_rgb, "│")
            ));
        }
        out.push(theme.fg(border_rgb, &format!("╰{}╯", "─".repeat(inner))));
        out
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
