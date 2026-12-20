use std::fmt::Write as _;

use crate::session::CommandPromptModal;
use crate::theme::Theme;

use super::SanitizedTerminalText;

pub(super) struct CommandPromptRenderer<'a>(pub(super) &'a CommandPromptModal);

impl CommandPromptRenderer<'_> {
    pub(super) fn draw(&self, out: &mut String, cols: u16, rows: u16, theme: Theme) {
        PromptLineFormat {
            input: &self.0.input,
            cursor: self.0.cursor,
            completions: &self.0.completions,
            error: self.0.error.as_deref(),
            notice: self.0.notice.as_deref(),
        }
        .draw(out, cols, rows, theme);
    }
}

struct PromptLineFormat<'a> {
    input: &'a str,
    cursor: usize,
    completions: &'a [String],
    error: Option<&'a str>,
    notice: Option<&'a str>,
}

impl PromptLineFormat<'_> {
    fn draw(self, out: &mut String, cols: u16, rows: u16, theme: Theme) {
        if cols < 6 || rows == 0 {
            return;
        }
        let width = usize::from(cols);
        let p = theme.palette();
        let line = if let Some(error) = self.error {
            let clean = SanitizedTerminalText(error).clean();
            format!(
                "{} {}",
                theme.fg_bg_bold(p.bg, p.red, " ! "),
                theme.fg_bg(p.red, p.surface, &clean)
            )
        } else if self.input.is_empty() {
            if let Some(notice) = self.notice {
                let clean = SanitizedTerminalText(notice).clean();
                format!(
                    "{} {}",
                    theme.fg_bg_bold(p.bg, p.primary, " : "),
                    theme.fg_bg(p.fg, p.surface, &clean)
                )
            } else {
                format!(
                    "{}{}",
                    theme.fg_bg_bold(p.primary, p.surface, ":"),
                    theme.fg_bg(
                        p.muted,
                        p.surface,
                        "new · rename-window · set-option · show-options · send-keys · Tab complete"
                    )
                )
            }
        } else {
            self.render_editable_input(theme)
        };
        let row = theme.surface_row(&line, width);
        let _ = write!(out, "\x1b[{rows};1H{row}");
    }

    fn render_editable_input(&self, theme: Theme) -> String {
        let p = theme.palette();
        let clean = SanitizedTerminalText(self.input).clean();
        let chars: Vec<char> = clean.chars().collect();
        let cursor = self.cursor.min(chars.len());
        let before: String = chars[..cursor].iter().collect();
        let mut rendered = String::new();
        rendered.push_str(&theme.fg_bg_bold(p.primary, p.surface, ":"));
        if !before.is_empty() {
            rendered.push_str(&theme.fg_bg(p.fg, p.surface, &before));
        }
        if cursor < chars.len() {
            let ch = chars[cursor].to_string();
            let after: String = chars[cursor + 1..].iter().collect();
            if theme.color {
                rendered.push_str(&theme.fg_bg(p.bg, p.primary, &ch));
            } else {
                let _ = write!(rendered, "\x1b[7m{ch}\x1b[27m");
            }
            if !after.is_empty() {
                rendered.push_str(&theme.fg_bg(p.fg, p.surface, &after));
            }
        } else {
            rendered.push_str(&theme.fg_bg(p.primary, p.surface, "█"));
            if let Some(hint) = self.completion_hint(&clean) {
                rendered.push_str(&theme.fg_bg(p.muted, p.surface, &hint));
            }
        }
        rendered
    }

    fn completion_hint(&self, clean_input: &str) -> Option<String> {
        let first = self.completions.first()?;
        let lower = clean_input.to_ascii_lowercase();
        let mut hint = String::new();
        if let Some(suffix) = first.strip_prefix(&lower)
            && !suffix.is_empty()
        {
            hint.push_str(suffix);
        }
        if self.completions.len() > 1 {
            let choices = self
                .completions
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let extra = if self.completions.len() > 4 {
                ", …"
            } else {
                ""
            };
            let _ = write!(hint, "  [{choices}{extra}]");
        }
        (!hint.is_empty()).then_some(hint)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemePreset;

    #[test]
    fn renders_cursor_at_middle_and_inline_completion_hint_at_end() {
        let theme = Theme::new(ThemePreset::Nord, true);
        let p = theme.palette();

        let mid = CommandPromptModal {
            input: "rename".into(),
            cursor: 2,
            ..Default::default()
        };
        let mut mid_out = String::new();
        CommandPromptRenderer(&mid).draw(&mut mid_out, 80, 24, theme);
        assert!(mid_out.contains(&theme.fg_bg(p.bg, p.primary, "n")));

        let no_color = Theme::new(ThemePreset::Nord, false);
        let mut no_color_out = String::new();
        CommandPromptRenderer(&mid).draw(&mut no_color_out, 80, 24, no_color);
        assert!(no_color_out.contains("\x1b[7mn\x1b[27m"));

        let end = CommandPromptModal {
            input: "ren".into(),
            cursor: 3,
            completions: vec!["rename".into(), "rename-window".into()],
            ..Default::default()
        };
        let mut end_out = String::new();
        CommandPromptRenderer(&end).draw(&mut end_out, 80, 24, theme);
        assert!(end_out.contains("ame"));
        assert!(end_out.contains("[rename, rename-window]"));
    }
}
