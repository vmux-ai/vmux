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
        for chunk in Vec::<String>::from(TextWrap(message, wrap)) {
            let styled = if theme.color {
                format!("{}{chunk}\x1b[0m", p.fg)
            } else {
                chunk
            };
            lines.push(styled);
        }
        if let Some(hint) = hint {
            lines.push(String::new());
            for (index, chunk) in Vec::<String>::from(TextWrap(hint, wrap.saturating_sub(6)))
                .into_iter()
                .enumerate()
            {
                if index == 0 {
                    let try_label = if theme.color {
                        format!("{}try\x1b[0m", p.gold)
                    } else {
                        "try".to_owned()
                    };
                    lines.push(format!("{try_label} {}", theme.muted(&chunk)));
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
