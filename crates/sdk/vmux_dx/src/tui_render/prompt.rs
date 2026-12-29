use super::cards::CardRenderer;
use super::text::TextWrap;
use super::{TerminalMode, TerminalModeOps};

impl From<(TerminalMode, &str, Option<&str>)> for CardRenderer {
    fn from((mode, message, hint): (TerminalMode, &str, Option<&str>)) -> Self {
        let theme = TerminalModeOps(mode).theme();
        let p = theme.palette;
        let mut lines = Vec::new();
        let wrap = usize::from(mode.width)
            .clamp(56, 86)
            .saturating_sub(6)
            .max(24);
        for chunk in TextWrap(message).lines(wrap) {
            let styled = if theme.color {
                format!("\x1b[38;2;{};{};{}m{chunk}\x1b[0m", p.fg.0, p.fg.1, p.fg.2)
            } else {
                chunk
            };
            lines.push(styled);
        }
        if let Some(hint) = hint {
            lines.push(String::new());
            for (index, chunk) in TextWrap(hint)
                .lines(wrap.saturating_sub(6))
                .into_iter()
                .enumerate()
            {
                if index == 0 {
                    lines.push(format!("{} {}", theme.gold("try"), theme.muted(&chunk)));
                } else {
                    lines.push(format!("    {}", theme.muted(&chunk)));
                }
            }
        }
        Self {
            mode,
            prefix: "",
            title: "vmux error".to_owned(),
            title_rgb: p.red,
            lines,
        }
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
pub(crate) struct PromptRenderer(pub(crate) TerminalMode);

#[cfg(test)]
impl PromptRenderer {
    pub(crate) fn error_card(self, message: &str, hint: Option<&str>) -> String {
        String::from(CardRenderer::from((self.0, message, hint)))
    }
}
