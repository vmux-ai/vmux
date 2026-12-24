use std::path::Path;
use std::sync::OnceLock;

use bevy_ecs::prelude::Resource;
use syntect::easy::HighlightLines;
use syntect::highlighting::{FontStyle, Style};
use syntect::parsing::{SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;
use vmux_ecs::event::{FileEncoding, FileLine, FoldGutter, StyledSpan};

use crate::platform::{EditorPlatform, Host};

#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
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

impl HighlightedFile {
    pub(crate) fn load(path: &Path, dark: bool) -> Result<Self, LoadError> {
        let bytes = match Host::read_bounded_regular(path, Highlighter::MAX_VIEW_BYTES) {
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
        let mut out = match bytes.len() as u64 > Highlighter::MAX_HIGHLIGHT_BYTES {
            true => Self::plain(&decoded.text, dark),
            false => Highlighter::highlight(&decoded.text, path, dark),
        };
        out.encoding = decoded.encoding;
        Ok(out)
    }

    fn plain(content: &str, dark: bool) -> Self {
        let theme = Highlighter::theme(dark);
        let fg = Highlighter::foreground(theme, dark);
        let mut lines = Vec::new();
        for (idx, line) in LinesWithEndings::from(content).enumerate() {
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
        static SET: OnceLock<SyntaxSet> = OnceLock::new();
        SET.get_or_init(two_face::syntax::extra_newlines)
    }

    pub(crate) fn syntax(path: &Path) -> &'static SyntaxReference {
        let syntaxes = Self::syntax_set();
        path.extension()
            .and_then(|e| e.to_str())
            .and_then(|ext| {
                syntaxes.find_syntax_by_extension(ext).or_else(|| {
                    ext.eq_ignore_ascii_case("ron")
                        .then(|| syntaxes.find_syntax_by_extension("rs"))
                        .flatten()
                })
            })
            .unwrap_or_else(|| syntaxes.find_syntax_plain_text())
    }

    pub(crate) fn theme(dark: bool) -> &'static syntect::highlighting::Theme {
        #[cfg(feature = "ui")]
        {
            vmux_ui::syntax::Palette::cached_theme(dark)
        }
        #[cfg(not(feature = "ui"))]
        {
            static THEMES: OnceLock<two_face::theme::EmbeddedLazyThemeSet> = OnceLock::new();
            let themes = THEMES.get_or_init(two_face::theme::extra);
            themes.get(if dark {
                two_face::theme::EmbeddedThemeName::Base16OceanDark
            } else {
                two_face::theme::EmbeddedThemeName::InspiredGithub
            })
        }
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
        StyledSpan {
            text: text.trim_end_matches(['\n', '\r']).to_string(),
            fg: [style.foreground.r, style.foreground.g, style.foreground.b],
            bold: style.font_style.contains(FontStyle::BOLD),
            italic: style.font_style.contains(FontStyle::ITALIC),
        }
    }

    pub(crate) fn snippet(code: &str, lang_token: &str, dark: bool) -> Vec<FileLine> {
        let syntaxes = Self::syntax_set();
        let syntax = syntaxes
            .find_syntax_by_token(lang_token)
            .or_else(|| syntaxes.find_syntax_by_extension(lang_token))
            .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
        Self { dark }.render_lines(syntax, code)
    }

    pub(crate) fn highlight(content: &str, path: &Path, dark: bool) -> HighlightedFile {
        HighlightedFile {
            lines: Self { dark }.render_lines(Self::syntax(path), content),
            encoding: FileEncoding::Utf8,
        }
    }

    fn render_lines(&self, syntax: &'static SyntaxReference, content: &str) -> Vec<FileLine> {
        let syntaxes = Self::syntax_set();
        let mut highlighter = HighlightLines::new(syntax, Self::theme(self.dark));
        let mut lines = Vec::new();
        for (index, line) in LinesWithEndings::from(content).enumerate() {
            let ranges = highlighter
                .highlight_line(line, syntaxes)
                .unwrap_or_default();
            let mut spans = Vec::new();
            for (style, text) in ranges {
                let span = Self::span(style, text);
                if !span.text.is_empty() {
                    spans.push(span);
                }
            }
            lines.push(FileLine {
                line_no: index as u32,
                fold: FoldGutter::None,
                indent_levels: 0,
                spans,
            });
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_keywords_distinctly() {
        let out = Highlighter::highlight("fn main() {}\n", Path::new("a.rs"), true);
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
            Highlighter::highlight("[package]\nname = \"x\"\n", Path::new("Cargo.toml"), true);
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
        let ron = Highlighter::highlight(
            "(\n    version: 1,\n    url: \"https://example.com\",\n)\n",
            Path::new("mcp.ron"),
            false,
        );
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
        let out = Highlighter::highlight("just text\n", Path::new("notes.xyzzy"), true);
        assert_eq!(
            Highlighter::syntax(Path::new("notes.xyzzy")).name,
            "Plain Text"
        );
        assert_eq!(out.lines.len(), 1);
    }

    #[test]
    fn line_count_matches_input() {
        let out = Highlighter::highlight("a\nb\nc\n", Path::new("a.txt"), true);
        assert_eq!(out.lines.len(), 3);
        assert_eq!(out.lines[2].line_no, 2);
    }

    #[test]
    fn load_rejects_missing_file() {
        let err = HighlightedFile::load(Path::new("/no/such/file.rs"), true).unwrap_err();
        assert!(err.to_string().contains("/no/such/file.rs"), "got: {err}");
    }

    #[test]
    fn load_rejects_directory() {
        let dir = std::env::temp_dir();
        let err = HighlightedFile::load(&dir, true).unwrap_err();
        assert!(
            err.to_string().to_lowercase().contains("not a file"),
            "got: {err}"
        );
    }

    #[test]
    fn load_serves_a_file_past_the_highlight_cap_without_colouring_it() {
        let mut p = std::env::temp_dir();
        p.push(format!("vmux-editor-large-{}.rs", std::process::id()));
        let line = "fn main() { let x = 1; }\n";
        std::fs::write(
            &p,
            line.repeat(1 + Highlighter::MAX_HIGHLIGHT_BYTES as usize / line.len()),
        )
        .unwrap();
        let out = HighlightedFile::load(&p, true).unwrap();
        let _ = std::fs::remove_file(&p);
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
        let mut p = std::env::temp_dir();
        p.push(format!("vmux-editor-{}.rs", std::process::id()));
        std::fs::write(&p, "fn x() {}\n").unwrap();
        let out = HighlightedFile::load(&p, true).unwrap();
        let _ = std::fs::remove_file(&p);
        assert_eq!(Highlighter::syntax(&p).name, "Rust");
        assert_eq!(out.lines.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn load_rejects_fifo_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("pipe.rs");
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let err = HighlightedFile::load(&fifo, true).unwrap_err();
        assert!(err.to_string().contains("not a file"), "got: {err}");
    }
}
