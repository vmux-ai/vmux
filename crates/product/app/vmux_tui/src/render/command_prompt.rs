use std::fmt::Write as _;

use crate::session::CommandPromptModal;
use crate::theme::{AnsiFgBg, AnsiFgBgBold, SurfaceRow, Theme};

use super::SanitizedTerminalText;

struct PromptCompletionHint<'a> {
    clean_input: &'a str,
    completions: &'a [String],
}

impl From<PromptCompletionHint<'_>> for Option<String> {
    fn from(source: PromptCompletionHint<'_>) -> Self {
        let first = source.completions.first()?;
        let lower = source.clean_input.to_ascii_lowercase();
        let mut hint = String::new();
        if let Some(suffix) = first.strip_prefix(&lower)
            && !suffix.is_empty()
        {
            hint.push_str(suffix);
        }
        if source.completions.len() > 1 {
            let choices = source
                .completions
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            let extra = if source.completions.len() > 4 {
                ", …"
            } else {
                ""
            };
            let _ = write!(hint, "  [{choices}{extra}]");
        }
        (!hint.is_empty()).then_some(hint)
    }
}

struct EditablePromptInput<'a> {
    input: &'a str,
    cursor: usize,
    completions: &'a [String],
    theme: Theme,
}

impl From<EditablePromptInput<'_>> for String {
    fn from(source: EditablePromptInput<'_>) -> Self {
        let theme = source.theme;
        let p = theme.palette;
        let clean = String::from(SanitizedTerminalText(source.input));
        let chars: Vec<char> = clean.chars().collect();
        let cursor = source.cursor.min(chars.len());
        let before: String = chars[..cursor].iter().collect();
        let mut rendered = String::new();
        rendered.push_str(&String::from(AnsiFgBgBold(
            theme, p.primary, p.surface, ":",
        )));
        if !before.is_empty() {
            rendered.push_str(&String::from(AnsiFgBg(theme, p.fg, p.surface, &before)));
        }
        if cursor < chars.len() {
            let ch = chars[cursor].to_string();
            let after: String = chars[cursor + 1..].iter().collect();
            if theme.color {
                rendered.push_str(&String::from(AnsiFgBg(theme, p.bg, p.primary, &ch)));
            } else {
                let _ = write!(rendered, "\x1b[7m{ch}\x1b[27m");
            }
            if !after.is_empty() {
                rendered.push_str(&String::from(AnsiFgBg(theme, p.fg, p.surface, &after)));
            }
        } else {
            rendered.push_str(&String::from(AnsiFgBg(theme, p.primary, p.surface, "█")));
            if let Some(hint) = Option::<String>::from(PromptCompletionHint {
                clean_input: &clean,
                completions: source.completions,
            }) {
                rendered.push_str(&String::from(AnsiFgBg(theme, p.muted, p.surface, &hint)));
            }
        }
        rendered
    }
}

pub(super) struct PromptLineFormat<'a> {
    pub(super) modal: &'a CommandPromptModal,
    pub(super) cols: u16,
    pub(super) rows: u16,
    pub(super) theme: Theme,
}

impl From<PromptLineFormat<'_>> for String {
    fn from(format: PromptLineFormat<'_>) -> Self {
        if format.cols < 6 || format.rows == 0 {
            return Self::new();
        }
        let width = usize::from(format.cols);
        let theme = format.theme;
        let p = theme.palette;
        let line = if let Some(error) = format.modal.error.as_deref() {
            let clean = String::from(SanitizedTerminalText(error));
            format!(
                "{} {}",
                String::from(AnsiFgBgBold(theme, p.bg, p.red, " ! ")),
                String::from(AnsiFgBg(theme, p.red, p.surface, &clean))
            )
        } else if format.modal.input.is_empty() {
            if let Some(notice) = format.modal.notice.as_deref() {
                let clean = String::from(SanitizedTerminalText(notice));
                format!(
                    "{} {}",
                    String::from(AnsiFgBgBold(theme, p.bg, p.primary, " : ")),
                    String::from(AnsiFgBg(theme, p.fg, p.surface, &clean))
                )
            } else {
                format!(
                    "{}{}",
                    String::from(AnsiFgBgBold(theme, p.primary, p.surface, ":")),
                    String::from(AnsiFgBg(
                        theme,
                        p.muted,
                        p.surface,
                        "new · rename-window · set-option · show-options · send-keys · Tab complete"
                    ))
                )
            }
        } else {
            Self::from(EditablePromptInput {
                input: &format.modal.input,
                cursor: format.modal.cursor,
                completions: &format.modal.completions,
                theme,
            })
        };
        let row = String::from(SurfaceRow(theme, &line, width));
        format!("\x1b[{};1H{row}", format.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemePreset;

    #[test]
    fn renders_cursor_at_middle_and_inline_completion_hint_at_end() {
        let theme = Theme::from((ThemePreset::Nord, true));
        let p = theme.palette;

        let mid = CommandPromptModal {
            input: "rename".into(),
            cursor: 2,
            ..Default::default()
        };
        let mid_out = String::from(PromptLineFormat {
            modal: &mid,
            cols: 80,
            rows: 24,
            theme,
        });
        assert!(mid_out.contains(&String::from(AnsiFgBg(theme, p.bg, p.primary, "n"))));

        let no_color = Theme::from((ThemePreset::Nord, false));
        let no_color_out = String::from(PromptLineFormat {
            modal: &mid,
            cols: 80,
            rows: 24,
            theme: no_color,
        });
        assert!(no_color_out.contains("\x1b[7mn\x1b[27m"));

        let end = CommandPromptModal {
            input: "ren".into(),
            cursor: 3,
            completions: vec!["rename".into(), "rename-window".into()],
            ..Default::default()
        };
        let end_out = String::from(PromptLineFormat {
            modal: &end,
            cols: 80,
            rows: 24,
            theme,
        });
        assert!(end_out.contains("ame"));
        assert!(end_out.contains("[rename, rename-window]"));
    }
}
