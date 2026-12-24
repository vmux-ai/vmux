use std::path::Path;
#[cfg(feature = "syntaxes")]
use std::path::PathBuf;

#[cfg(feature = "syntaxes")]
use syntect::highlighting::{
    FontStyle, HighlightIterator, HighlightState, Highlighter as SyntectHighlighter, Style,
};
#[cfg(feature = "syntaxes")]
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference};
#[cfg(all(test, feature = "syntaxes"))]
use syntect::util::LinesWithEndings;
#[cfg(feature = "syntaxes")]
use vmux_ui::syntax::Palette;

use crate::event::StyledSpan;

#[cfg(not(feature = "syntaxes"))]
const PLAIN_LIGHT_FG: [u8; 3] = [0x1f, 0x23, 0x28];
#[cfg(not(feature = "syntaxes"))]
const PLAIN_DARK_FG: [u8; 3] = [0xe6, 0xed, 0xf3];

pub(crate) struct Highlighter<'a>(pub(crate) &'a Path);

impl Highlighter<'_> {
    #[cfg(test)]
    pub(crate) fn file(&self, content: &str) -> Vec<Vec<StyledSpan>> {
        #[cfg(feature = "syntaxes")]
        {
            let mut state = FileHighlightState::new(FileHighlightState::syntax(self.0));
            let mut lines = Vec::new();
            for line in LinesWithEndings::from(content) {
                lines.push(state.highlight_line(line));
            }
            lines
        }
        #[cfg(not(feature = "syntaxes"))]
        {
            let _ = self.0;
            let mut lines = Vec::new();
            for line in content.split_inclusive('\n') {
                lines.push(FileHighlight::plain_line(line));
            }
            lines
        }
    }

    pub(crate) fn line(&self, text: &str) -> Vec<StyledSpan> {
        #[cfg(feature = "syntaxes")]
        {
            let mut state = FileHighlightState::new(FileHighlightState::syntax(self.0));
            state.highlight_line(text)
        }
        #[cfg(not(feature = "syntaxes"))]
        {
            let _ = self.0;
            FileHighlight::plain_line(text)
        }
    }
}

pub(crate) struct FileHighlight {
    content: String,
    #[cfg(feature = "syntaxes")]
    path: PathBuf,
    offset: usize,
    lines: Vec<Vec<StyledSpan>>,
    #[cfg(feature = "syntaxes")]
    state: Option<FileHighlightState>,
    cancel: vmux_job::blocking::CancelToken,
    #[cfg(test)]
    highlighted_lines: usize,
}

#[cfg(feature = "syntaxes")]
struct FileHighlightState {
    parse: ParseState,
    light: HighlightState,
    dark: HighlightState,
}

#[cfg(feature = "syntaxes")]
impl FileHighlightState {
    fn syntax(path: &Path) -> &'static SyntaxReference {
        let syntaxes = Palette::syntax_set();
        path.extension()
            .and_then(|extension| extension.to_str())
            .and_then(|extension| syntaxes.find_syntax_by_extension(extension))
            .unwrap_or_else(|| syntaxes.find_syntax_plain_text())
    }

    fn span(light: Style, dark: Style, text: &str) -> StyledSpan {
        StyledSpan {
            text: text.trim_end_matches(['\n', '\r']).to_string(),
            light_fg: [light.foreground.r, light.foreground.g, light.foreground.b],
            dark_fg: [dark.foreground.r, dark.foreground.g, dark.foreground.b],
            bold: light.font_style.contains(FontStyle::BOLD)
                || dark.font_style.contains(FontStyle::BOLD),
            italic: light.font_style.contains(FontStyle::ITALIC)
                || dark.font_style.contains(FontStyle::ITALIC),
        }
    }

    fn new(syntax: &SyntaxReference) -> Self {
        let light = SyntectHighlighter::new(Palette::cached_theme(false));
        let dark = SyntectHighlighter::new(Palette::cached_theme(true));
        Self {
            parse: ParseState::new(syntax),
            light: HighlightState::new(&light, ScopeStack::new()),
            dark: HighlightState::new(&dark, ScopeStack::new()),
        }
    }

    fn highlight_line(&mut self, line: &str) -> Vec<StyledSpan> {
        let syntaxes = Palette::syntax_set();
        let ops = self.parse.parse_line(line, syntaxes).unwrap_or_default();
        let light_hl = SyntectHighlighter::new(Palette::cached_theme(false));
        let dark_hl = SyntectHighlighter::new(Palette::cached_theme(true));
        let light_iter = HighlightIterator::new(&mut self.light, &ops, line, &light_hl);
        let dark_iter = HighlightIterator::new(&mut self.dark, &ops, line, &dark_hl);
        let mut spans = Vec::new();
        for ((light, light_text), (dark, dark_text)) in light_iter.zip(dark_iter) {
            let text = if light_text == dark_text {
                light_text
            } else {
                dark_text
            };
            let span = Self::span(light, dark, text);
            if !span.text.is_empty() {
                spans.push(span);
            }
        }
        spans
    }
}

impl FileHighlight {
    #[cfg(not(feature = "syntaxes"))]
    fn plain_line(text: &str) -> Vec<StyledSpan> {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            return Vec::new();
        }
        vec![StyledSpan {
            text: text.to_string(),
            light_fg: PLAIN_LIGHT_FG,
            dark_fg: PLAIN_DARK_FG,
            bold: false,
            italic: false,
        }]
    }

    pub(crate) fn new(content: String, path: &Path) -> Self {
        #[cfg(not(feature = "syntaxes"))]
        let _ = path;
        Self {
            content,
            #[cfg(feature = "syntaxes")]
            path: path.to_path_buf(),
            offset: 0,
            lines: Vec::new(),
            #[cfg(feature = "syntaxes")]
            state: None,
            cancel: vmux_job::blocking::CancelToken::none(),
            #[cfg(test)]
            highlighted_lines: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_cancel(mut self, cancel: vmux_job::blocking::CancelToken) -> Self {
        self.cancel = cancel;
        self
    }

    #[cfg(test)]
    pub(super) fn take_highlighted_lines(&mut self) -> usize {
        std::mem::take(&mut self.highlighted_lines)
    }

    pub(crate) fn line(
        &mut self,
        number: u32,
    ) -> Result<Option<Vec<StyledSpan>>, super::repository::GitError> {
        if number == 0 {
            return Ok(None);
        }
        #[cfg(feature = "syntaxes")]
        if self.state.is_none() {
            self.state = Some(FileHighlightState::new(FileHighlightState::syntax(
                &self.path,
            )));
        }
        #[cfg(feature = "syntaxes")]
        let state = self
            .state
            .as_mut()
            .expect("the file syntax state is initialized");
        while self.lines.len() < number as usize && self.offset < self.content.len() {
            if self.cancel.is_canceled() {
                return Err(super::repository::GitError(
                    "git command canceled".to_string(),
                ));
            }
            let Some(remainder) = self.content.get(self.offset..) else {
                break;
            };
            let length = remainder
                .find('\n')
                .map_or(remainder.len(), |index| index + 1);
            let line = remainder.get(..length).unwrap_or(remainder);
            #[cfg(feature = "syntaxes")]
            let spans = state.highlight_line(line);
            #[cfg(not(feature = "syntaxes"))]
            let spans = Self::plain_line(line);
            self.lines.push(spans);
            #[cfg(test)]
            {
                self.highlighted_lines += 1;
            }
            self.offset += length;
        }
        Ok(self.lines.get(number as usize - 1).cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "syntaxes")]
    #[test]
    fn highlights_with_github_colours() {
        let lines = Highlighter(Path::new("a.rs")).file("fn main() {}\n");
        assert_eq!(lines.len(), 1);
        let colors: std::collections::HashSet<_> =
            lines[0].iter().map(|span| span.dark_fg).collect();
        assert!(colors.len() > 1, "expected multiple colors");
        assert!(
            lines[0]
                .iter()
                .any(|span| span.light_fg == [207, 34, 46] && span.dark_fg == [255, 123, 114])
        );
    }

    #[cfg(not(feature = "syntaxes"))]
    #[test]
    fn headless_fallback_emits_plain_uncolored_span() {
        let lines = Highlighter(Path::new("a.rs")).file("fn main() {}\n\n");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].len(), 1);
        assert_eq!(lines[0][0].text, "fn main() {}");
        assert_eq!(lines[0][0].light_fg, PLAIN_LIGHT_FG);
        assert_eq!(lines[0][0].dark_fg, PLAIN_DARK_FG);
        assert!(!lines[0][0].bold);
        assert!(!lines[0][0].italic);
        assert!(lines[1].is_empty());
    }

    #[test]
    fn single_line_independent() {
        let spans = Highlighter(Path::new("a.rs")).line("let x = 1;");
        let joined: String = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "let x = 1;");
    }

    #[test]
    fn incremental_file_highlighting_preserves_multiline_syntax_and_cached_prefixes() {
        let content = "fn main() {\n/*\nlet value = 42;\n*/\nlet answer = 7;\n}\n";
        let expected = Highlighter(Path::new("main.rs")).file(content);
        let mut highlight = FileHighlight::new(content.to_string(), Path::new("main.rs"));

        assert_eq!(highlight.line(3).unwrap(), Some(expected[2].clone()));
        assert_eq!(highlight.take_highlighted_lines(), 3);
        assert_eq!(highlight.line(5).unwrap(), Some(expected[4].clone()));
        assert_eq!(highlight.take_highlighted_lines(), 2);
        assert_eq!(highlight.line(1).unwrap(), Some(expected[0].clone()));
        assert_eq!(highlight.take_highlighted_lines(), 0);
    }

    #[cfg(feature = "host")]
    #[test]
    fn canceled_file_highlighting_stops_before_the_next_requested_line() {
        let runtime = crate::GitRuntime::default();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel(1);
        let (resume_tx, resume_rx) = std::sync::mpsc::sync_channel(1);
        let (done_tx, done_rx) = std::sync::mpsc::sync_channel(1);
        let task = runtime
            .interactive
            .try_spawn_with_cancel(None, move |cancel| {
                let mut highlight =
                    FileHighlight::new("line\nline\n".to_string(), Path::new("file.txt"))
                        .with_cancel(cancel);
                highlight.line(1).unwrap();
                ready_tx.send(()).unwrap();
                resume_rx.recv().unwrap();
                done_tx.send(highlight.line(2)).unwrap();
            })
            .ok()
            .unwrap();
        ready_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();

        drop(task);
        resume_tx.send(()).unwrap();

        let result = done_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(result.unwrap_err().0, "git command canceled");
    }
}
