use std::fmt::Write as _;

use crate::session::CommandPromptModal;
use crate::theme::Theme;

use super::SanitizedTerminalText;

pub(super) struct CommandPromptRenderer<'a>(pub(super) &'a CommandPromptModal);

impl CommandPromptRenderer<'_> {
    pub(super) fn draw(&self, out: &mut String, cols: u16, rows: u16, theme: Theme) {
        if cols < 6 || rows == 0 {
            return;
        }
        let width = usize::from(cols);
        let p = theme.palette();
        let line = if let Some(error) = self.0.error.as_deref() {
            let clean = SanitizedTerminalText(error).clean();
            format!(
                "{} {}",
                theme.fg_bg_bold(p.bg, p.red, " ! "),
                theme.fg_bg(p.red, p.surface, &clean)
            )
        } else if self.0.input.is_empty() {
            format!(
                "{}{}",
                theme.fg_bg_bold(p.primary, p.surface, ":"),
                theme.fg_bg(
                    p.muted,
                    p.surface,
                    "new [name] [-c dir] · rename · kill-session · project add <path> · cd"
                )
            )
        } else {
            let clean = SanitizedTerminalText(&self.0.input).clean();
            format!(
                "{}{}",
                theme.fg_bg_bold(p.primary, p.surface, ":"),
                theme.fg_bg(p.fg, p.surface, &format!("{clean}█"))
            )
        };
        let row = theme.surface_row(&line, width);
        let _ = write!(out, "\x1b[{rows};1H{row}");
    }
}
