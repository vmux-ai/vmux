use std::path::Path;

use syntect::highlighting::{
    HighlightIterator, HighlightState, Highlighter as SyntectHighlighter, Theme,
};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference};
use vmux_contract::event::{FileLine, FoldGutter, StyledSpan};
use vmux_syntax::{CachedTheme, GrammarPack, HighlightSpan, ResolvedGrammar};

use crate::host::highlight::Highlighter;
use crate::lsp::semantic::{SemanticHighlight, SemanticLine};
use crate::rope::{LineCount, LineSlice, Rope};

#[derive(bevy_ecs::prelude::Component)]
pub struct HighlightCache {
    syntax: &'static SyntaxReference,
    theme: &'static Theme,
    pub dark: bool,
    befores: Vec<(ParseState, HighlightState)>,
    spans: Vec<Vec<StyledSpan>>,
    pub(crate) semantic: SemanticHighlight,
    plain: bool,
    pub language: String,
}

impl From<&Path> for HighlightCache {
    fn from(path: &Path) -> Self {
        Self::from((path, true))
    }
}

impl From<(&Path, bool)> for HighlightCache {
    fn from((path, dark): (&Path, bool)) -> Self {
        let syntax = ResolvedGrammar::from(path).0;
        let language = if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ron"))
        {
            "RON".to_string()
        } else {
            syntax.name.clone()
        };
        Self {
            language,
            syntax,
            theme: CachedTheme::from(dark).0,
            dark,
            befores: Vec::new(),
            spans: Vec::new(),
            semantic: Default::default(),
            plain: false,
        }
    }
}

impl From<(&Path, bool, bool)> for HighlightCache {
    fn from((path, dark, plain): (&Path, bool, bool)) -> Self {
        Self {
            plain,
            ..Self::from((path, dark))
        }
    }
}

pub struct HighlightSchemeUpdated(pub bool);

impl From<(&mut HighlightCache, bool)> for HighlightSchemeUpdated {
    fn from((cache, dark): (&mut HighlightCache, bool)) -> Self {
        if cache.dark == dark {
            return Self(false);
        }
        cache.dark = dark;
        cache.theme = CachedTheme::from(dark).0;
        cache.befores.clear();
        cache.spans.clear();
        Self(true)
    }
}

pub struct HighlightInvalidated;

impl From<(&mut HighlightCache, usize)> for HighlightInvalidated {
    fn from((cache, line): (&mut HighlightCache, usize)) -> Self {
        cache.befores.truncate(line + 1);
        cache.spans.truncate(line);
        Self
    }
}

pub struct HighlightedLines(pub Vec<FileLine>);

impl From<(&mut HighlightCache, &Rope, usize, usize)> for HighlightedLines {
    fn from((cache, rope, start, end): (&mut HighlightCache, &Rope, usize, usize)) -> Self {
        let total = LineCount::from(rope).0;
        let end = end.min(total);
        if start >= end {
            return Self(Vec::new());
        }
        if cache.plain {
            let fg = <[u8; 3]>::from(Highlighter { dark: cache.dark });
            let mut out = Vec::with_capacity(end - start);
            for i in start..end {
                let text: String = LineSlice::from((rope, i))
                    .0
                    .into_iter()
                    .filter(|c| !matches!(c, '\n' | '\r'))
                    .collect();
                let spans = match text.is_empty() {
                    true => Vec::new(),
                    false => vec![StyledSpan {
                        text,
                        fg,
                        bold: false,
                        italic: false,
                    }],
                };
                out.push(FileLine {
                    line_no: i as u32,
                    fold: FoldGutter::None,
                    indent_levels: 0,
                    spans: Vec::from(SemanticLine {
                        highlight: &cache.semantic,
                        line: i as u32,
                        spans,
                        dark: cache.dark,
                    }),
                });
            }
            return Self(out);
        }
        if cache.befores.is_empty() {
            let hl = SyntectHighlighter::new(cache.theme);
            cache.befores.push((
                ParseState::new(cache.syntax),
                HighlightState::new(&hl, ScopeStack::new()),
            ));
        }
        if cache.befores.len() <= end && cache.befores.len() <= total {
            let ss = GrammarPack::default().0;
            let hl = SyntectHighlighter::new(cache.theme);
            while cache.befores.len() <= end && cache.befores.len() - 1 < total {
                let i = cache.befores.len() - 1;
                let (mut ps, mut hs) = cache.befores[i].clone();
                let text: String = LineSlice::from((rope, i)).0.into_iter().collect();
                let ops = ps.parse_line(&text, ss).unwrap_or_default();
                let spans = HighlightIterator::new(&mut hs, &ops, &text, &hl)
                    .map(|(style, text)| {
                        let span = HighlightSpan::from((style, text));
                        StyledSpan {
                            text: span.text,
                            fg: span.fg,
                            bold: span.bold,
                            italic: span.italic,
                        }
                    })
                    .filter(|span| !span.text.is_empty())
                    .collect();
                if cache.spans.len() <= i {
                    cache.spans.resize(i + 1, Vec::new());
                }
                cache.spans[i] = spans;
                cache.befores.push((ps, hs));
            }
        }
        let mut out = Vec::with_capacity(end - start);
        for i in start..end {
            let spans = cache.spans.get(i).cloned().unwrap_or_default();
            let spans = Vec::from(SemanticLine {
                highlight: &cache.semantic,
                line: i as u32,
                spans,
                dark: cache.dark,
            });
            out.push(FileLine {
                line_no: i as u32,
                fold: FoldGutter::None,
                indent_levels: 0,
                spans,
            });
        }
        Self(out)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;
    use crate::rope::{LineToChar, RopeInsert};

    #[test]
    fn window_line_numbers_and_text() {
        let mut c = HighlightCache::from(Path::new("a.rs"));
        let r = Rope::from("fn a() {}\nlet x = 1;\nstruct S;\n");
        let w = HighlightedLines::from((&mut c, &r, 1, 3)).0;
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].line_no, 1);
        let joined: String = w[0].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.trim_end(), "let x = 1;");
    }

    #[test]
    fn invalidate_recomputes_tail() {
        let mut c = HighlightCache::from(Path::new("a.rs"));
        let mut r = Rope::from("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let _ = HighlightedLines::from((&mut c, &r, 0, 3));
        let _ = RopeInsert::from((&mut r, 0, "// "));
        let _ = HighlightInvalidated::from((&mut c, 0));
        let w = HighlightedLines::from((&mut c, &r, 2, 3)).0;
        let joined: String = w[0].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.trim_end(), "let c = 3;");
    }

    #[test]
    fn invalidating_a_later_line_keeps_the_lines_above_it() {
        let mut c = HighlightCache::from(Path::new("a.rs"));
        let mut r = Rope::from("let a = 1;\nlet b = 2;\nlet c = 3;\n");
        let _ = HighlightedLines::from((&mut c, &r, 0, 3));
        let first = c.spans[0].clone();
        let start = LineToChar::from((&r, 1)).0;
        let _ = RopeInsert::from((&mut r, start, "// "));
        let _ = HighlightInvalidated::from((&mut c, 1));
        assert_eq!(
            c.spans.len(),
            1,
            "only the edited line and below are dropped"
        );
        let w = HighlightedLines::from((&mut c, &r, 1, 2)).0;
        let joined: String = w[0].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.trim_end(), "// let b = 2;");
        assert_eq!(c.spans[0], first, "the line above was not re-rendered");
    }

    #[test]
    fn a_window_below_what_was_rendered_still_resolves() {
        let mut c = HighlightCache::from(Path::new("a.rs"));
        let r = Rope::from("let x = 1;\n".repeat(200));
        let _ = HighlightedLines::from((&mut c, &r, 0, 5));
        let w = HighlightedLines::from((&mut c, &r, 150, 155)).0;
        assert_eq!(w.len(), 5);
        assert_eq!(w[0].line_no, 150);
        let joined: String = w[0].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.trim_end(), "let x = 1;");
    }

    #[test]
    fn a_plain_cache_still_serves_the_text() {
        let mut c = HighlightCache::from((Path::new("a.rs"), true, true));
        let r = Rope::from("fn main() {}\nlet x = 1;\n");
        let w = HighlightedLines::from((&mut c, &r, 0, 2)).0;
        assert_eq!(w.len(), 2);
        assert_eq!(w[0].spans[0].text, "fn main() {}");
        assert_eq!(w[1].spans[0].text, "let x = 1;");
    }

    #[test]
    fn a_plain_cache_keeps_no_parser_state() {
        let mut c = HighlightCache::from((Path::new("a.rs"), true, true));
        let r = Rope::from("let x = 1;\n".repeat(500));
        let _ = HighlightedLines::from((&mut c, &r, 0, 500));
        assert!(c.befores.is_empty());
    }

    #[test]
    fn a_plain_cache_drops_the_line_ending_whichever_it_is() {
        let mut c = HighlightCache::from((Path::new("a.rs"), true, true));
        let r = Rope::from("fn main() {}\r\nlet x = 1;\r\n");
        let w = HighlightedLines::from((&mut c, &r, 0, 2)).0;
        assert_eq!(w[0].spans[0].text, "fn main() {}");
        assert_eq!(w[1].spans[0].text, "let x = 1;");
    }

    #[test]
    fn a_plain_cache_uses_one_colour() {
        let mut c = HighlightCache::from((Path::new("a.rs"), true, true));
        let r = Rope::from("fn main() {}\n");
        let w = HighlightedLines::from((&mut c, &r, 0, 1)).0;
        assert_eq!(w[0].spans.len(), 1, "no colour means no splitting");
    }

    #[test]
    fn multicolor_for_code() {
        let mut c = HighlightCache::from(Path::new("a.rs"));
        let r = Rope::from("fn main() {}\n");
        let w = HighlightedLines::from((&mut c, &r, 0, 1)).0;
        let colors: HashSet<_> = w[0].spans.iter().map(|s| s.fg).collect();
        assert!(colors.len() > 1);
    }

    #[test]
    fn switching_color_scheme_recolors_cached_lines_without_shared_globals() {
        let mut dark = HighlightCache::from((Path::new("a.rs"), true));
        let mut light = HighlightCache::from((Path::new("a.rs"), false));
        let r = Rope::from("fn main() {}\n");
        let dark_before = HighlightedLines::from((&mut dark, &r, 0, 1)).0;
        let light_before = HighlightedLines::from((&mut light, &r, 0, 1)).0;
        assert_ne!(dark_before[0].spans, light_before[0].spans);
        assert!(HighlightSchemeUpdated::from((&mut dark, false)).0);
        let dark_after = HighlightedLines::from((&mut dark, &r, 0, 1)).0;
        assert_eq!(dark_after[0].spans, light_before[0].spans);
    }
}
