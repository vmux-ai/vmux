use crate::tui_theme::{Rgb, TextMeasure};

use super::{TerminalMode, TerminalModeOps};

pub(crate) struct CardRenderer {
    pub(crate) mode: TerminalMode,
    pub(crate) prefix: &'static str,
    pub(crate) title: String,
    pub(crate) title_rgb: Rgb,
    pub(crate) lines: Vec<String>,
}

impl From<CardRenderer> for String {
    fn from(card: CardRenderer) -> Self {
        let theme = TerminalModeOps(card.mode).theme();
        let total = usize::from(card.mode.width).clamp(56, 86);
        let inner = total.saturating_sub(4);
        let title_plain = format!(" {} ", card.title);
        let fill = total.saturating_sub(3 + TextMeasure(&title_plain).display_width());
        let styled_title = if theme.color {
            format!(
                "\x1b[1;38;2;{};{};{}m{title_plain}\x1b[0m",
                card.title_rgb.0, card.title_rgb.1, card.title_rgb.2
            )
        } else {
            title_plain
        };
        let mut out = String::new();
        if !card.prefix.is_empty() {
            out.push_str(&theme.muted(card.prefix));
            out.push('\n');
        }
        out.push_str(&theme.muted("╭─"));
        out.push_str(&styled_title);
        out.push_str(&theme.muted(&format!("{}╮\n", "─".repeat(fill))));
        for line in &card.lines {
            let trimmed = format!("{:.inner$}", TextMeasure(line));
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
}
