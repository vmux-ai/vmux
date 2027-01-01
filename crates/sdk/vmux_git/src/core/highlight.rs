#[cfg(test)]
use std::mem;
use std::path::Path;
#[cfg(feature = "syntaxes")]
use std::path::PathBuf;

#[cfg(feature = "syntaxes")]
use syntect::highlighting::{
    FontStyle, HighlightIterator, HighlightState, Highlighter as SyntectHighlighter,
};
#[cfg(feature = "syntaxes")]
use syntect::parsing::{ParseState, ScopeStack};
#[cfg(all(test, feature = "syntaxes"))]
use syntect::util::LinesWithEndings;
use vmux_job::worker::CancelToken;
#[cfg(feature = "syntaxes")]
use vmux_syntax::{CachedTheme, GrammarPack, ResolvedGrammar};

use crate::event::StyledSpan;

#[cfg(not(feature = "syntaxes"))]
const PLAIN_LIGHT_FG: [u8; 3] = [0x1f, 0x23, 0x28];
#[cfg(not(feature = "syntaxes"))]
const PLAIN_DARK_FG: [u8; 3] = [0xe6, 0xed, 0xf3];

pub(crate) struct HighlightedLine(pub(crate) Vec<StyledSpan>);

#[cfg(not(feature = "syntaxes"))]
impl From<&str> for HighlightedLine {
    fn from(text: &str) -> Self {
        let text = text.trim_end_matches(['\n', '\r']);
        if text.is_empty() {
            return Self(Vec::new());
        }
        Self(vec![StyledSpan {
            text: text.to_string(),
            light_fg: PLAIN_LIGHT_FG,
            dark_fg: PLAIN_DARK_FG,
            bold: false,
            italic: false,
        }])
    }
}

impl From<(&Path, &str)> for HighlightedLine {
    fn from((path, text): (&Path, &str)) -> Self {
        #[cfg(feature = "syntaxes")]
        {
            let mut state = FileHighlightState::from(path);
            Self::from((&mut state, text))
        }
        #[cfg(not(feature = "syntaxes"))]
        {
            let _ = path;
            Self::from(text)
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
    cancel: CancelToken,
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
impl From<&Path> for FileHighlightState {
    fn from(path: &Path) -> Self {
        let syntax = ResolvedGrammar::from(path).0;
        let light = SyntectHighlighter::new(CachedTheme::from(false).0);
        let dark = SyntectHighlighter::new(CachedTheme::from(true).0);
        Self {
            parse: ParseState::new(syntax),
            light: HighlightState::new(&light, ScopeStack::new()),
            dark: HighlightState::new(&dark, ScopeStack::new()),
        }
    }
}

#[cfg(feature = "syntaxes")]
impl From<(&mut FileHighlightState, &str)> for HighlightedLine {
    fn from((state, line): (&mut FileHighlightState, &str)) -> Self {
        let syntaxes = GrammarPack::default().0;
        let ops = state.parse.parse_line(line, syntaxes).unwrap_or_default();
        let light_hl = SyntectHighlighter::new(CachedTheme::from(false).0);
        let dark_hl = SyntectHighlighter::new(CachedTheme::from(true).0);
        let light_iter = HighlightIterator::new(&mut state.light, &ops, line, &light_hl);
        let dark_iter = HighlightIterator::new(&mut state.dark, &ops, line, &dark_hl);
        let mut spans = Vec::new();
        for ((light, light_text), (dark, dark_text)) in light_iter.zip(dark_iter) {
            let text = if light_text == dark_text {
                light_text
            } else {
                dark_text
            };
            let trimmed = text.trim_end_matches(['\n', '\r']);
            if !trimmed.is_empty() {
                spans.push(StyledSpan {
                    text: trimmed.to_string(),
                    light_fg: [light.foreground.r, light.foreground.g, light.foreground.b],
                    dark_fg: [dark.foreground.r, dark.foreground.g, dark.foreground.b],
                    bold: light.font_style.contains(FontStyle::BOLD)
                        || dark.font_style.contains(FontStyle::BOLD),
                    italic: light.font_style.contains(FontStyle::ITALIC)
                        || dark.font_style.contains(FontStyle::ITALIC),
                });
            }
        }
        Self(spans)
    }
}

impl From<(String, &Path)> for FileHighlight {
    fn from((content, path): (String, &Path)) -> Self {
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
            cancel: CancelToken::default(),
            #[cfg(test)]
            highlighted_lines: 0,
        }
    }
}

pub(crate) struct HighlightedFileLine(pub(crate) Option<Vec<StyledSpan>>);

impl TryFrom<(&mut FileHighlight, u32)> for HighlightedFileLine {
    type Error = super::repository::GitError;

    fn try_from((highlight, number): (&mut FileHighlight, u32)) -> Result<Self, Self::Error> {
        if number == 0 {
            return Ok(Self(None));
        }
        #[cfg(feature = "syntaxes")]
        let state = highlight
            .state
            .get_or_insert_with(|| FileHighlightState::from(highlight.path.as_path()));
        while highlight.lines.len() < number as usize && highlight.offset < highlight.content.len()
        {
            if bool::from(&highlight.cancel) {
                return Err(super::repository::GitError(
                    "git command canceled".to_string(),
                ));
            }
            let Some(remainder) = highlight.content.get(highlight.offset..) else {
                break;
            };
            let length = remainder
                .find('\n')
                .map_or(remainder.len(), |index| index + 1);
            let line = remainder.get(..length).unwrap_or(remainder);
            #[cfg(feature = "syntaxes")]
            let spans = HighlightedLine::from((&mut *state, line)).0;
            #[cfg(not(feature = "syntaxes"))]
            let spans = HighlightedLine::from(line).0;
            highlight.lines.push(spans);
            #[cfg(test)]
            {
                highlight.highlighted_lines += 1;
            }
            highlight.offset += length;
        }
        Ok(Self(highlight.lines.get(number as usize - 1).cloned()))
    }
}

#[cfg(test)]
impl FileHighlight {
    pub(crate) fn with_cancel(mut self, cancel: CancelToken) -> Self {
        self.cancel = cancel;
        self
    }

    pub(super) fn take_highlighted_lines(&mut self) -> usize {
        mem::take(&mut self.highlighted_lines)
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "syntaxes")]
    use std::collections::HashSet;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn highlight_file(path: &Path, content: &str) -> Vec<Vec<StyledSpan>> {
        #[cfg(feature = "syntaxes")]
        {
            let mut state = FileHighlightState::from(path);
            let mut lines = Vec::new();
            for line in LinesWithEndings::from(content) {
                lines.push(HighlightedLine::from((&mut state, line)).0);
            }
            lines
        }
        #[cfg(not(feature = "syntaxes"))]
        {
            let _ = path;
            let mut lines = Vec::new();
            for line in content.split_inclusive('\n') {
                lines.push(HighlightedLine::from(line).0);
            }
            lines
        }
    }

    #[cfg(feature = "syntaxes")]
    #[test]
    fn highlights_with_github_colours() {
        let lines = highlight_file(Path::new("a.rs"), "fn main() {}\n");
        assert_eq!(lines.len(), 1);
        let colors: HashSet<_> = lines[0].iter().map(|span| span.dark_fg).collect();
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
        let lines = highlight_file(Path::new("a.rs"), "fn main() {}\n\n");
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
        let spans = HighlightedLine::from((Path::new("a.rs"), "let x = 1;")).0;
        let joined: String = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(joined, "let x = 1;");
    }

    #[test]
    fn incremental_file_highlighting_preserves_multiline_syntax_and_cached_prefixes() {
        let content = "fn main() {\n/*\nlet value = 42;\n*/\nlet answer = 7;\n}\n";
        let expected = highlight_file(Path::new("main.rs"), content);
        let mut highlight = FileHighlight::from((content.to_string(), Path::new("main.rs")));

        assert_eq!(
            HighlightedFileLine::try_from((&mut highlight, 3))
                .unwrap()
                .0,
            Some(expected[2].clone())
        );
        assert_eq!(highlight.take_highlighted_lines(), 3);
        assert_eq!(
            HighlightedFileLine::try_from((&mut highlight, 5))
                .unwrap()
                .0,
            Some(expected[4].clone())
        );
        assert_eq!(highlight.take_highlighted_lines(), 2);
        assert_eq!(
            HighlightedFileLine::try_from((&mut highlight, 1))
                .unwrap()
                .0,
            Some(expected[0].clone())
        );
        assert_eq!(highlight.take_highlighted_lines(), 0);
    }

    #[test]
    fn canceled_file_highlighting_stops_before_the_next_requested_line() {
        let runtime = crate::Runtime::default();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let (resume_tx, resume_rx) = mpsc::sync_channel(1);
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let task = crate::GitTask::try_from((
            &runtime.interactive,
            None,
            move |cancel| {
                let mut highlight =
                    FileHighlight::from(("line\nline\n".to_string(), Path::new("file.txt")))
                        .with_cancel(cancel);
                HighlightedFileLine::try_from((&mut highlight, 1)).unwrap();
                ready_tx.send(()).unwrap();
                resume_rx.recv().unwrap();
                done_tx
                    .send(HighlightedFileLine::try_from((&mut highlight, 2)).map(|line| line.0))
                    .unwrap();
            },
            true,
        ))
        .ok()
        .unwrap();
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();

        drop(task);
        resume_tx.send(()).unwrap();

        let result = done_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(result.unwrap_err().0, "git command canceled");
    }
}
