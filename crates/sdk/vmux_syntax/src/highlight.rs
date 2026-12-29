#[cfg(feature = "syntaxes")]
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Style};
#[cfg(feature = "syntaxes")]
use syntect::parsing::SyntaxReference;
#[cfg(feature = "syntaxes")]
use syntect::util::LinesWithEndings;

#[cfg(feature = "syntaxes")]
use crate::{CachedTheme, GrammarPack, ResolvedGrammar};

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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HighlightedLines(pub Vec<Vec<HighlightSpan>>);

#[cfg(feature = "syntaxes")]
impl From<(&SyntaxReference, &str, bool)> for HighlightedLines {
    fn from((syntax, content, dark): (&SyntaxReference, &str, bool)) -> Self {
        let syntaxes = GrammarPack::default().0;
        let mut highlighter = HighlightLines::new(syntax, CachedTheme::from(dark).0);
        let mut lines = Vec::new();
        for line in LinesWithEndings::from(content) {
            let ranges = highlighter
                .highlight_line(line, syntaxes)
                .unwrap_or_default();
            let mut spans = Vec::new();
            for (style, text) in ranges {
                let span = HighlightSpan::from((style, text));
                if !span.text.is_empty() {
                    spans.push(span);
                }
            }
            lines.push(spans);
        }
        Self(lines)
    }
}

#[cfg(feature = "syntaxes")]
impl From<(&str, &str, bool)> for HighlightedLines {
    fn from((code, lang_token, dark): (&str, &str, bool)) -> Self {
        Self::from((ResolvedGrammar::from(lang_token).0, code, dark))
    }
}

#[cfg(all(test, feature = "syntaxes"))]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn highlights_rust_code_into_distinct_colored_spans() {
        let lines = HighlightedLines::from(("fn main() {}\n", "rust", true)).0;
        assert_eq!(lines.len(), 1);
        let joined: String = lines[0].iter().map(|span| span.text.as_str()).collect();
        assert_eq!(joined, "fn main() {}");
        let colors: HashSet<_> = lines[0].iter().map(|span| span.fg).collect();
        assert!(colors.len() > 1, "expected multiple colors, got {colors:?}");
    }
}
