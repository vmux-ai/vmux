use std::collections::HashMap;
use std::mem;
use std::sync::OnceLock;

use syntect::highlighting::Highlighter;
use syntect::parsing::ScopeStack;
use vmux_contract::event::StyledSpan;

use crate::host::highlight::Highlighter as EditorHighlighter;
pub use vmux_lsp::semantic::{DeltaTokens, SemanticKind, SemanticLegend, SemanticToken};

#[derive(Default)]
pub struct SemanticHighlight {
    by_line: HashMap<u32, Vec<(u32, u32, SemanticKind)>>,
}

impl From<Vec<SemanticToken>> for SemanticHighlight {
    fn from(tokens: Vec<SemanticToken>) -> Self {
        let mut by_line: HashMap<u32, Vec<(u32, u32, SemanticKind)>> = HashMap::new();
        for token in tokens {
            by_line.entry(token.line).or_default().push((
                token.utf16_start,
                token.utf16_len,
                token.kind,
            ));
        }
        Self { by_line }
    }
}

pub struct SemanticLine<'a> {
    pub highlight: &'a SemanticHighlight,
    pub line: u32,
    pub spans: Vec<StyledSpan>,
    pub dark: bool,
}

impl From<SemanticLine<'_>> for Vec<StyledSpan> {
    fn from(input: SemanticLine<'_>) -> Self {
        let Some(tokens) = input.highlight.by_line.get(&input.line) else {
            return input.spans;
        };
        let chars: Vec<char> = input.spans.iter().flat_map(|s| s.text.chars()).collect();
        if chars.is_empty() {
            return input.spans;
        }
        static DARK: OnceLock<[[u8; 3]; 7]> = OnceLock::new();
        static LIGHT: OnceLock<[[u8; 3]; 7]> = OnceLock::new();
        let palette = *(if input.dark { &DARK } else { &LIGHT }).get_or_init(|| {
            let theme = EditorHighlighter::theme(input.dark);
            let highlighter = Highlighter::new(theme);
            let mut resolved = [[0u8; 3]; 7];
            for (slot, kind) in SemanticKind::ALL.iter().enumerate() {
                let mut stack = ScopeStack::new();
                if let Ok(scope) = kind.as_ref().parse() {
                    stack.push(scope);
                }
                let style = highlighter.style_for_stack(stack.as_slice());
                resolved[slot] = [style.foreground.r, style.foreground.g, style.foreground.b];
            }
            resolved
        });
        let mut overrides: Vec<Option<[u8; 3]>> = vec![None; chars.len()];
        for (utf16_start, utf16_len, kind) in tokens {
            let target_end = utf16_start.saturating_add(*utf16_len);
            let mut start = chars.len();
            let mut end = chars.len();
            let mut seen = 0u32;
            for (index, ch) in chars.iter().enumerate() {
                if start == chars.len() && seen >= *utf16_start {
                    start = index;
                }
                if seen >= target_end {
                    end = index;
                    break;
                }
                seen += ch.len_utf16() as u32;
            }
            let slot = SemanticKind::ALL
                .iter()
                .position(|candidate| candidate == kind)
                .unwrap_or_default();
            let colour = palette[slot];
            for slot in overrides.iter_mut().take(end.min(chars.len())).skip(start) {
                *slot = Some(colour);
            }
        }

        let mut out: Vec<StyledSpan> = Vec::with_capacity(input.spans.len());
        let mut at = 0usize;
        for span in input.spans {
            let mut run = String::new();
            let mut run_colour = None;
            let mut started = false;
            for ch in span.text.chars() {
                let colour = overrides[at.min(overrides.len() - 1)];
                if started && colour != run_colour {
                    out.push(StyledSpan {
                        text: mem::take(&mut run),
                        fg: run_colour.unwrap_or(span.fg),
                        bold: span.bold,
                        italic: span.italic,
                    });
                }
                run_colour = colour;
                started = true;
                run.push(ch);
                at += 1;
            }
            if !run.is_empty() {
                out.push(StyledSpan {
                    text: run,
                    fg: run_colour.unwrap_or(span.fg),
                    bold: span.bold,
                    italic: span.italic,
                });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl SemanticHighlight {
        fn sample_span(text: &str) -> StyledSpan {
            StyledSpan {
                text: text.to_string(),
                fg: [0xc0, 0xc5, 0xce],
                bold: false,
                italic: false,
            }
        }

        fn colour(kind: SemanticKind, dark: bool) -> [u8; 3] {
            let theme = EditorHighlighter::theme(dark);
            let highlighter = Highlighter::new(theme);
            let mut stack = ScopeStack::new();
            if let Ok(scope) = kind.as_ref().parse() {
                stack.push(scope);
            }
            let style = highlighter.style_for_stack(stack.as_slice());
            [style.foreground.r, style.foreground.g, style.foreground.b]
        }
    }

    #[test]
    fn a_token_recolours_only_what_it_covers() {
        let hl = SemanticHighlight::from(vec![SemanticToken {
            line: 0,
            utf16_start: 4,
            utf16_len: 3,
            kind: SemanticKind::Type,
        }]);
        let out = Vec::from(SemanticLine {
            highlight: &hl,
            line: 0,
            spans: vec![SemanticHighlight::sample_span("let Foo = 1;")],
            dark: true,
        });
        let texts: Vec<_> = out.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, vec!["let ", "Foo", " = 1;"]);
        assert_eq!(
            out[1].fg,
            SemanticHighlight::colour(SemanticKind::Type, true)
        );
        assert_eq!(
            out[0].fg,
            [0xc0, 0xc5, 0xce],
            "the rest keeps syntect's colour"
        );
    }

    #[test]
    fn a_token_spanning_two_syntect_spans_is_coloured_throughout() {
        let hl = SemanticHighlight::from(vec![SemanticToken {
            line: 0,
            utf16_start: 0,
            utf16_len: 6,
            kind: SemanticKind::Function,
        }]);
        let out = Vec::from(SemanticLine {
            highlight: &hl,
            line: 0,
            spans: vec![
                SemanticHighlight::sample_span("foo"),
                SemanticHighlight::sample_span("bar!"),
            ],
            dark: true,
        });
        let coloured: String = out
            .iter()
            .filter(|s| s.fg == SemanticHighlight::colour(SemanticKind::Function, true))
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(coloured, "foobar");
    }

    #[test]
    fn columns_are_utf16() {
        let hl = SemanticHighlight::from(vec![SemanticToken {
            line: 0,
            utf16_start: 9,
            utf16_len: 3,
            kind: SemanticKind::Type,
        }]);
        let out = Vec::from(SemanticLine {
            highlight: &hl,
            line: 0,
            spans: vec![SemanticHighlight::sample_span("let 😀 = Foo;")],
            dark: true,
        });
        let coloured: String = out
            .iter()
            .filter(|s| s.fg == SemanticHighlight::colour(SemanticKind::Type, true))
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(coloured, "Foo");
    }

    #[test]
    fn a_line_with_no_tokens_is_left_alone() {
        let hl = SemanticHighlight::from(vec![SemanticToken {
            line: 5,
            utf16_start: 0,
            utf16_len: 3,
            kind: SemanticKind::Type,
        }]);
        let out = Vec::from(SemanticLine {
            highlight: &hl,
            line: 0,
            spans: vec![SemanticHighlight::sample_span("untouched")],
            dark: true,
        });
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].fg, [0xc0, 0xc5, 0xce]);
    }
}
