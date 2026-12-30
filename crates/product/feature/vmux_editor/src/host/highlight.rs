use std::path::Path;

use bevy_ecs::prelude::Component;
use syntect::highlighting::Style;
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use vmux_contract::event::{FileEncoding, FileLine, FoldGutter, StyledSpan};
use vmux_syntax::{CachedTheme, GrammarPack, HighlightSpan, HighlightedLines, ResolvedGrammar};

use crate::platform::BoundedRegularFile;

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HighlightScheme {
    pub(crate) dark: bool,
}

impl Default for HighlightScheme {
    fn default() -> Self {
        Self { dark: true }
    }
}

#[derive(Debug)]
pub(crate) struct HighlightedFile {
    pub lines: Vec<FileLine>,
    pub encoding: FileEncoding,
}

impl TryFrom<(&Path, bool)> for HighlightedFile {
    type Error = LoadError;

    fn try_from((path, dark): (&Path, bool)) -> Result<Self, Self::Error> {
        let bytes = match BoundedRegularFile::try_from((path, Highlighter::MAX_VIEW_BYTES))
            .map(|file| file.0)
        {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                return Err(LoadError::Unreadable(format!(
                    "file too large (max {} bytes)",
                    Highlighter::MAX_VIEW_BYTES
                )));
            }
            Err(error) if error.kind() == std::io::ErrorKind::InvalidInput => {
                return Err(LoadError::Unreadable(format!(
                    "not a file: {}",
                    path.display()
                )));
            }
            Err(error) => {
                return Err(LoadError::Unreadable(format!(
                    "cannot open {}: {error}",
                    path.display()
                )));
            }
        };
        let Ok(decoded) = crate::encoding::DecodedText::try_from(bytes.as_slice()) else {
            return Err(LoadError::Binary);
        };
        let mut out = if bytes.len() as u64 > Highlighter::MAX_HIGHLIGHT_BYTES {
            let theme = Highlighter::theme(dark);
            let fg = Highlighter::foreground(theme, dark);
            let mut lines = Vec::new();
            for (idx, line) in LinesWithEndings::from(decoded.text.as_str()).enumerate() {
                lines.push(FileLine {
                    line_no: idx as u32,
                    fold: FoldGutter::None,
                    indent_levels: 0,
                    spans: vec![StyledSpan {
                        text: line.trim_end_matches(['\n', '\r']).to_string(),
                        fg,
                        bold: false,
                        italic: false,
                    }],
                });
            }
            Self {
                lines,
                encoding: FileEncoding::Utf8,
            }
        } else {
            Self::from((decoded.text.as_str(), path, dark))
        };
        out.encoding = decoded.encoding;
        Ok(out)
    }
}

impl From<(&str, &Path, bool)> for HighlightedFile {
    fn from((content, path, dark): (&str, &Path, bool)) -> Self {
        Self {
            lines: RenderedLines::from((Highlighter { dark }, Highlighter::syntax(path), content))
                .0,
            encoding: FileEncoding::Utf8,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LoadError {
    Binary,
    Unreadable(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Binary => f.write_str("not a text file"),
            Self::Unreadable(message) => f.write_str(message),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Highlighter {
    dark: bool,
}

impl Highlighter {
    pub(crate) const MAX_VIEW_BYTES: u64 = 50 * 1024 * 1024;
    pub(crate) const MAX_HIGHLIGHT_BYTES: u64 = 5 * 1024 * 1024;

    pub(crate) fn syntax_set() -> &'static SyntaxSet {
        GrammarPack::default().0
    }

    pub(crate) fn syntax(path: &Path) -> &'static SyntaxReference {
        ResolvedGrammar::from(path).0
    }

    pub(crate) fn theme(dark: bool) -> &'static syntect::highlighting::Theme {
        CachedTheme::from(dark).0
    }

    pub(crate) fn foreground(theme: &syntect::highlighting::Theme, dark: bool) -> [u8; 3] {
        theme.settings.foreground.map_or(
            if dark {
                [0xe6, 0xed, 0xf3]
            } else {
                [0x1f, 0x23, 0x28]
            },
            |color| [color.r, color.g, color.b],
        )
    }

    pub(crate) fn span(style: Style, text: &str) -> StyledSpan {
        let span = HighlightSpan::from((style, text));
        StyledSpan {
            text: span.text,
            fg: span.fg,
            bold: span.bold,
            italic: span.italic,
        }
    }
}

pub(crate) struct HighlightedSnippet(pub(crate) Vec<FileLine>);

impl From<(&str, &str, bool)> for HighlightedSnippet {
    fn from((code, lang_token, dark): (&str, &str, bool)) -> Self {
        Self(
            RenderedLines::from((
                Highlighter { dark },
                ResolvedGrammar::from(lang_token).0,
                code,
            ))
            .0,
        )
    }
}

struct RenderedLines(Vec<FileLine>);

impl From<(Highlighter, &'static SyntaxReference, &str)> for RenderedLines {
    fn from((highlighter, syntax, content): (Highlighter, &'static SyntaxReference, &str)) -> Self {
        Self(
            HighlightedLines::from((syntax, content, highlighter.dark))
                .0
                .into_iter()
                .enumerate()
                .map(|(index, line)| FileLine {
                    line_no: index as u32,
                    fold: FoldGutter::None,
                    indent_levels: 0,
                    spans: line
                        .into_iter()
                        .map(|span| StyledSpan {
                            text: span.text,
                            fg: span.fg,
                            bold: span.bold,
                            italic: span.italic,
                        })
                        .collect(),
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_keywords_distinctly() {
        let out = HighlightedFile::from(("fn main() {}\n", Path::new("a.rs"), true));
        assert_eq!(Highlighter::syntax(Path::new("a.rs")).name, "Rust");
        assert_eq!(out.lines.len(), 1);
        assert_eq!(out.lines[0].line_no, 0);
        let joined: String = out.lines[0].spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined.trim_end(), "fn main() {}");
        let distinct: std::collections::HashSet<_> =
            out.lines[0].spans.iter().map(|s| s.fg).collect();
        assert!(
            distinct.len() > 1,
            "expected multiple colors, got {distinct:?}"
        );
    }

    #[test]
    fn recognizes_toml() {
        let out =
            HighlightedFile::from(("[package]\nname = \"x\"\n", Path::new("Cargo.toml"), true));
        assert_eq!(Highlighter::syntax(Path::new("Cargo.toml")).name, "TOML");
        let colors: std::collections::HashSet<_> = out
            .lines
            .iter()
            .flat_map(|l| l.spans.iter().map(|s| s.fg))
            .collect();
        assert!(colors.len() > 1, "expected highlighting, got {colors:?}");
    }

    #[test]
    fn recognizes_languages_beyond_syntect_defaults() {
        for file in [
            "a.ts", "a.tsx", "a.go", "a.py", "a.kt", "a.swift", "a.zig", "mcp.ron",
        ] {
            assert_ne!(
                Highlighter::syntax(Path::new(file)).name,
                "Plain Text",
                "{file} not recognized"
            );
        }
        let ron = HighlightedFile::from((
            "(\n    version: 1,\n    url: \"https://example.com\",\n)\n",
            Path::new("mcp.ron"),
            false,
        ));
        let colors: std::collections::HashSet<_> = ron
            .lines
            .iter()
            .flat_map(|l| l.spans.iter().map(|s| s.fg))
            .collect();
        assert!(
            colors.len() > 1,
            "expected RON highlighting, got {colors:?}"
        );
    }

    #[test]
    fn unknown_extension_is_plaintext_single_span() {
        let out = HighlightedFile::from(("just text\n", Path::new("notes.xyzzy"), true));
        assert_eq!(
            Highlighter::syntax(Path::new("notes.xyzzy")).name,
            "Plain Text"
        );
        assert_eq!(out.lines.len(), 1);
    }

    #[test]
    fn line_count_matches_input() {
        let out = HighlightedFile::from(("a\nb\nc\n", Path::new("a.txt"), true));
        assert_eq!(out.lines.len(), 3);
        assert_eq!(out.lines[2].line_no, 2);
    }

    #[test]
    fn load_rejects_missing_file() {
        let err = HighlightedFile::try_from((Path::new("/no/such/file.rs"), true)).unwrap_err();
        assert!(err.to_string().contains("/no/such/file.rs"), "got: {err}");
    }

    #[test]
    fn load_rejects_directory() {
        let dir = vmux_test::TempDir::new("vmux-ed-hl-dir").unwrap();
        let err = HighlightedFile::try_from((dir.path(), true)).unwrap_err();
        assert!(
            err.to_string().to_lowercase().contains("not a file"),
            "got: {err}"
        );
    }

    #[test]
    fn load_serves_a_file_past_the_highlight_cap_without_colouring_it() {
        let dir = vmux_test::TempDir::new("vmux-ed-hl-large").unwrap();
        let line = "fn main() { let x = 1; }\n";
        let p = dir
            .write_file(
                "large.rs",
                line.repeat(1 + Highlighter::MAX_HIGHLIGHT_BYTES as usize / line.len()),
            )
            .unwrap();
        let out = HighlightedFile::try_from((p.as_path(), true)).unwrap();
        assert_eq!(
            Highlighter::syntax(&p).name,
            "Rust",
            "the language is still recognised"
        );
        assert!(
            out.lines.iter().all(|l| l.spans.len() <= 1),
            "a line past the cap is one span, not a syntect parse"
        );
    }

    #[test]
    fn load_reads_and_highlights() {
        let dir = vmux_test::TempDir::new("vmux-ed-hl-read").unwrap();
        let p = dir.write_file("sample.rs", "fn x() {}\n").unwrap();
        let out = HighlightedFile::try_from((p.as_path(), true)).unwrap();
        assert_eq!(Highlighter::syntax(&p).name, "Rust");
        assert_eq!(out.lines.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_fifo_without_blocking() {
        let dir = vmux_test::TempDir::new("vmux-ed-hl-fifo").unwrap();
        let fifo = dir.join("pipe.rs");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let err = HighlightedFile::try_from((fifo.as_path(), true)).unwrap_err();
        assert!(err.to_string().contains("not a file"), "got: {err}");
    }
}
