use std::fmt::Write as _;

use vmux_api::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermLine,
};

use crate::emulator::{EmulatorMetrics, EmulatorRow, TermRowRef, TerminalEmulator};
use crate::grid::CellFlags;
use crate::runtime::ProcessRuntimeError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureOptions {
    pub start_line: Option<i32>,
    pub end_line: Option<i32>,
    pub escape_sequences: bool,
    pub join_lines: bool,
    pub alternate_screen: bool,
}

pub(crate) struct CaptureText<'a>(pub(crate) CaptureOptions, pub(crate) &'a TerminalEmulator);

impl TryFrom<CaptureText<'_>> for String {
    type Error = ProcessRuntimeError;

    fn try_from(CaptureText(options, emulator): CaptureText<'_>) -> Result<Self, Self::Error> {
        if options.alternate_screen && !emulator.modes.alt_screen {
            return Err(ProcessRuntimeError::NoAlternateScreen);
        }
        let metrics = EmulatorMetrics::from(emulator);
        let num_cols = metrics.cols;
        let (top, bottom) = (metrics.top_line, metrics.bottom_line);
        let offset = metrics.display_offset;
        let start = options.start_line.unwrap_or(-offset).clamp(top, bottom);
        let end = options
            .end_line
            .unwrap_or(bottom - offset)
            .clamp(top, bottom);
        if start > end {
            return Ok(Self::new());
        }
        let mut rows = Vec::with_capacity((end - start + 1) as usize);
        for line_idx in start..=end {
            let wrapped = num_cols > 0
                && EmulatorRow::from((emulator, line_idx))
                    .0
                    .and_then(|row| row.cells.get(num_cols - 1))
                    .is_some_and(|cell| (cell.flags & CellFlags::WRAPLINE) != CellFlags::EMPTY);
            let row_idx = (line_idx - top) as usize;
            let line = TermLine::from(TermRowRef {
                emulator,
                row_idx,
                offset: -top,
                preserve_indexed: options.escape_sequences,
            });
            rows.push((line, wrapped));
        }
        Ok(Self::from(CaptureFormatter {
            rows: &rows,
            options,
        }))
    }
}

pub(crate) struct CaptureFormatter<'a> {
    pub(crate) rows: &'a [(TermLine, bool)],
    pub(crate) options: CaptureOptions,
}

impl From<CaptureFormatter<'_>> for String {
    fn from(formatter: CaptureFormatter<'_>) -> Self {
        let mut out = Self::new();
        let mut prev_wrapped = false;
        for (idx, (line, wrapped)) in formatter.rows.iter().enumerate() {
            let keep_trailing = formatter.options.join_lines && *wrapped;
            if idx > 0 && !(formatter.options.join_lines && prev_wrapped) {
                out.push('\n');
            }
            if formatter.options.escape_sequences {
                let mut spans = line.spans.as_slice();
                let mut trimmed_tail = None;
                if !keep_trailing {
                    while let Some((last, rest)) = spans.split_last() {
                        let visible_style = last.bg != TermColor::Default
                            || (last.flags & (FLAG_INVERSE | FLAG_UNDERLINE | FLAG_STRIKETHROUGH))
                                != 0;
                        if visible_style {
                            break;
                        }
                        let stripped = last.text.trim_end_matches(' ');
                        if stripped.is_empty() {
                            spans = rest;
                        } else {
                            if stripped.len() < last.text.len() {
                                trimmed_tail = Some(stripped);
                            }
                            break;
                        }
                    }
                }
                let mut cur_fg = TermColor::Default;
                let mut cur_bg = TermColor::Default;
                let mut cur_flags = 0u16;
                for (span_idx, span) in spans.iter().enumerate() {
                    let text = if span_idx + 1 == spans.len()
                        && let Some(tail) = trimmed_tail
                    {
                        tail
                    } else {
                        span.text.as_str()
                    };
                    if span.fg != cur_fg || span.bg != cur_bg || span.flags != cur_flags {
                        out.push_str(&Self::from(SgrStyle {
                            fg: &span.fg,
                            bg: &span.bg,
                            flags: span.flags,
                        }));
                        cur_fg = span.fg.clone();
                        cur_bg = span.bg.clone();
                        cur_flags = span.flags;
                    }
                    out.push_str(text);
                }
                if cur_fg != TermColor::Default || cur_bg != TermColor::Default || cur_flags != 0 {
                    out.push_str("\x1b[0m");
                }
            } else {
                let mut text = Self::new();
                for span in &line.spans {
                    text.push_str(&span.text);
                }
                if !keep_trailing {
                    while text.ends_with(' ') {
                        text.pop();
                    }
                }
                out.push_str(&text);
            }
            prev_wrapped = *wrapped;
        }
        out
    }
}

struct SgrStyle<'a> {
    fg: &'a TermColor,
    bg: &'a TermColor,
    flags: u16,
}

impl From<SgrStyle<'_>> for String {
    fn from(style: SgrStyle<'_>) -> Self {
        if *style.fg == TermColor::Default && *style.bg == TermColor::Default && style.flags == 0 {
            return Self::from("\x1b[0m");
        }
        let mut out = Self::from("\x1b[0");
        if style.flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if style.flags & FLAG_DIM != 0 {
            out.push_str(";2");
        }
        if style.flags & FLAG_ITALIC != 0 {
            out.push_str(";3");
        }
        if style.flags & FLAG_UNDERLINE != 0 {
            out.push_str(";4");
        }
        if style.flags & FLAG_INVERSE != 0 {
            out.push_str(";7");
        }
        if style.flags & FLAG_STRIKETHROUGH != 0 {
            out.push_str(";9");
        }
        match *style.fg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => {
                let _ = write!(out, ";{}", 30 + i);
            }
            TermColor::Indexed(i) if i < 16 => {
                let _ = write!(out, ";{}", 90 + (i - 8));
            }
            TermColor::Indexed(i) => {
                let _ = write!(out, ";38;5;{i}");
            }
            TermColor::Rgb(r, g, b) => {
                let _ = write!(out, ";38;2;{r};{g};{b}");
            }
        }
        match *style.bg {
            TermColor::Default => {}
            TermColor::Indexed(i) if i < 8 => {
                let _ = write!(out, ";{}", 40 + i);
            }
            TermColor::Indexed(i) if i < 16 => {
                let _ = write!(out, ";{}", 100 + (i - 8));
            }
            TermColor::Indexed(i) => {
                let _ = write!(out, ";48;5;{i}");
            }
            TermColor::Rgb(r, g, b) => {
                let _ = write!(out, ";48;2;{r};{g};{b}");
            }
        }
        out.push('m');
        out
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use tokio::sync::broadcast;

    use super::*;
    use crate::emulator::{EmulatorScrolled, TerminalEmulator};
    use crate::pty::PtyInputWriter;

    fn make_emulator(cols: u16, rows: u16) -> TerminalEmulator {
        let (tx, _rx) = broadcast::channel(16);
        TerminalEmulator::new(
            cols,
            rows,
            PtyInputWriter::from(Box::new(io::sink()) as Box<dyn io::Write + Send>),
            tx,
        )
    }

    #[test]
    fn capture_supports_negative_scrollback_range_ansi_join_and_alt_screen() {
        let mut emu = make_emulator(10, 3);
        emu.advance_term_only(b"line0\r\nline1\r\nline2\r\nline3\r\nline4");

        let history = String::try_from(CaptureText(
            CaptureOptions {
                start_line: Some(-2),
                end_line: Some(0),
                ..Default::default()
            },
            &emu,
        ))
        .unwrap();
        assert_eq!(history, "line0\nline1\nline2");

        let mut wrap_emu = make_emulator(6, 4);
        wrap_emu.advance_term_only(b"abcdefghij\r\nnext");
        let joined = String::try_from(CaptureText(
            CaptureOptions {
                start_line: Some(0),
                end_line: Some(2),
                join_lines: true,
                ..Default::default()
            },
            &wrap_emu,
        ))
        .unwrap();
        assert_eq!(joined, "abcdefghij\nnext");

        let mut ansi_emu = make_emulator(20, 2);
        ansi_emu.advance_term_only(b"\x1b[1;31merr\x1b[0m ok");
        let styled = String::try_from(CaptureText(
            CaptureOptions {
                start_line: Some(0),
                end_line: Some(0),
                escape_sequences: true,
                ..Default::default()
            },
            &ansi_emu,
        ))
        .unwrap();
        assert!(
            styled.contains("\x1b[0;1;31merr\x1b[0m ok"),
            "got: {styled:?}"
        );

        assert!(
            String::try_from(CaptureText(
                CaptureOptions {
                    alternate_screen: true,
                    ..Default::default()
                },
                &ansi_emu,
            ))
            .is_err()
        );
        ansi_emu.advance_term_only(b"\x1b[?1049h\x1b[Halt-view");
        let alt = String::try_from(CaptureText(
            CaptureOptions {
                start_line: Some(0),
                end_line: Some(0),
                alternate_screen: true,
                ..Default::default()
            },
            &ansi_emu,
        ))
        .unwrap();
        assert_eq!(alt, "alt-view");
    }

    #[test]
    fn capture_applies_viewport_offset_and_preserves_indexed_256_colors() {
        let mut emu = make_emulator(12, 3);
        emu.advance_term_only(b"row0\r\nrow1\r\nrow2\r\nrow3\r\nrow4");
        let _ = EmulatorScrolled::from((&mut emu, 2));
        let scrolled = String::try_from(CaptureText(
            CaptureOptions {
                escape_sequences: true,
                ..Default::default()
            },
            &emu,
        ))
        .unwrap();
        assert_eq!(scrolled, "row0\nrow1\nrow2");

        let mut indexed = make_emulator(12, 2);
        indexed.advance_term_only(b"\x1b[38;5;52mX\x1b[0m");
        let styled = String::try_from(CaptureText(
            CaptureOptions {
                start_line: Some(0),
                end_line: Some(0),
                escape_sequences: true,
                ..Default::default()
            },
            &indexed,
        ))
        .unwrap();
        assert_eq!(styled, "\x1b[0;38;5;52mX\x1b[0m");
    }
}
