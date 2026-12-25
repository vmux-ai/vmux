#[cfg(feature = "syntaxes")]
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Style};
#[cfg(feature = "syntaxes")]
use syntect::parsing::SyntaxReference;
#[cfg(feature = "syntaxes")]
use syntect::util::LinesWithEndings;

#[cfg(feature = "syntaxes")]
use crate::Palette;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HighlightSpan {
    pub text: String,
    pub fg: [u8; 3],
    pub bold: bool,
    pub italic: bool,
}

impl From<(Style, &str)> for HighlightSpan {
    fn from((style, text): (Style, &str)) -> Self {
        Self {
            text: text.trim_end_matches(['\n', '\r']).to_string(),
            fg: [style.foreground.r, style.foreground.g, style.foreground.b],
            bold: style.font_style.contains(FontStyle::BOLD),
            italic: style.font_style.contains(FontStyle::ITALIC),
        }
    }
}

#[cfg(feature = "syntaxes")]
impl HighlightSpan {
    pub fn highlight_lines(syntax: &SyntaxReference, content: &str, dark: bool) -> Vec<Vec<Self>> {
        let syntaxes = Palette::syntax_set();
        let mut highlighter = HighlightLines::new(syntax, Palette::cached_theme(dark));
        let mut lines = Vec::new();
        for line in LinesWithEndings::from(content) {
            let ranges = highlighter
                .highlight_line(line, syntaxes)
                .unwrap_or_default();
            let mut spans = Vec::new();
            for (style, text) in ranges {
                let span = Self::from((style, text));
                if !span.text.is_empty() {
                    spans.push(span);
                }
            }
            lines.push(spans);
        }
        lines
    }

    pub fn highlight_code(code: &str, lang_token: &str, dark: bool) -> Vec<Vec<Self>> {
        Self::highlight_lines(Palette::syntax_for_token(lang_token), code, dark)
    }
}

#[cfg(all(test, feature = "syntaxes"))]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn highlights_rust_code_into_distinct_colored_spans() {
        let lines = HighlightSpan::highlight_code("fn main() {}\n", "rust", true);
        assert_eq!(lines.len(), 1);
        let joined: String = lines[0].iter().map(|span| span.text.as_str()).collect();
        assert_eq!(joined, "fn main() {}");
        let colors: HashSet<_> = lines[0].iter().map(|span| span.fg).collect();
        assert!(colors.len() > 1, "expected multiple colors, got {colors:?}");
    }
}
