use std::fmt::Write as _;

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{TermMode, cell::Flags as CellFlags},
};
use vmux_ecs::event::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermLine,
};

use crate::emulator::{TermRowRef, TerminalEmulator};
use crate::runtime::ProcessRuntimeError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CaptureOptions {
    pub start_line: Option<i32>,
    pub end_line: Option<i32>,
    pub escape_sequences: bool,
    pub join_lines: bool,
    pub alternate_screen: bool,
}

impl CaptureOptions {
    pub(crate) fn capture(
        self,
        emulator: &TerminalEmulator,
    ) -> Result<String, ProcessRuntimeError> {
        if self.alternate_screen && !emulator.term.mode().contains(TermMode::ALT_SCREEN) {
            return Err(ProcessRuntimeError::NoAlternateScreen);
        }
        let grid = emulator.term.grid();
        let num_cols = grid.columns();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let offset = grid.display_offset() as i32;
        let start = self.start_line.unwrap_or(-offset).clamp(top, bottom);
        let end = self.end_line.unwrap_or(bottom - offset).clamp(top, bottom);
        if start > end {
            return Ok(String::new());
        }
        let mut rows = Vec::with_capacity((end - start + 1) as usize);
        for line_idx in start..=end {
            let row = &grid[Line(line_idx)];
            let wrapped = num_cols > 0
                && row[Column(num_cols - 1)]
                    .flags
                    .contains(CellFlags::WRAPLINE);
            let row_idx = (line_idx - top) as usize;
            let line = TermRowRef {
                term: &emulator.term,
                row_idx,
                offset: -top,
            }
            .line(self.escape_sequences);
            rows.push((line, wrapped));
        }
        Ok(CaptureFormatter {
            rows: &rows,
            options: self,
        }
        .format())
    }
}

pub(crate) struct CaptureFormatter<'a> {
    pub(crate) rows: &'a [(TermLine, bool)],
    pub(crate) options: CaptureOptions,
}

impl CaptureFormatter<'_> {
    pub(crate) fn format(self) -> String {
        let mut out = String::new();
        let mut prev_wrapped = false;
        for (idx, (line, wrapped)) in self.rows.iter().enumerate() {
            let keep_trailing = self.options.join_lines && *wrapped;
            let text = if self.options.escape_sequences {
                Self::format_ansi_line(line, keep_trailing)
            } else {
                Self::format_plain_line(line, keep_trailing)
            };
            if idx > 0 && !(self.options.join_lines && prev_wrapped) {
                out.push('\n');
            }
            out.push_str(&text);
            prev_wrapped = *wrapped;
        }
        out
    }

    fn format_plain_line(line: &TermLine, keep_trailing: bool) -> String {
        let mut text = String::new();
        for span in &line.spans {
            text.push_str(&span.text);
        }
        if !keep_trailing {
            while text.ends_with(' ') {
                text.pop();
            }
        }
        text
    }

    fn format_ansi_line(line: &TermLine, keep_trailing: bool) -> String {
        let mut spans = line.spans.as_slice();
        let mut trimmed_tail = None;
        if !keep_trailing {
            while let Some((last, rest)) = spans.split_last() {
                let visible_style = last.bg != TermColor::Default
                    || (last.flags & (FLAG_INVERSE | FLAG_UNDERLINE | FLAG_STRIKETHROUGH)) != 0;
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
        let mut out = String::new();
        let mut cur_fg = TermColor::Default;
        let mut cur_bg = TermColor::Default;
        let mut cur_flags = 0u16;
        for (idx, span) in spans.iter().enumerate() {
            let text = if idx + 1 == spans.len()
                && let Some(tail) = trimmed_tail
            {
                tail
            } else {
                span.text.as_str()
            };
            if span.fg != cur_fg || span.bg != cur_bg || span.flags != cur_flags {
                SgrStyle {
                    fg: &span.fg,
                    bg: &span.bg,
                    flags: span.flags,
                }
                .append_to(&mut out);
                cur_fg = span.fg.clone();
                cur_bg = span.bg.clone();
                cur_flags = span.flags;
            }
            out.push_str(text);
        }
        if cur_fg != TermColor::Default || cur_bg != TermColor::Default || cur_flags != 0 {
            out.push_str("\x1b[0m");
        }
        out
    }
}

struct SgrStyle<'a> {
    fg: &'a TermColor,
    bg: &'a TermColor,
    flags: u16,
}

impl SgrStyle<'_> {
    fn append_to(self, out: &mut String) {
        if *self.fg == TermColor::Default && *self.bg == TermColor::Default && self.flags == 0 {
            out.push_str("\x1b[0m");
            return;
        }
        out.push_str("\x1b[0");
        if self.flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if self.flags & FLAG_DIM != 0 {
            out.push_str(";2");
        }
        if self.flags & FLAG_ITALIC != 0 {
            out.push_str(";3");
        }
        if self.flags & FLAG_UNDERLINE != 0 {
            out.push_str(";4");
        }
        if self.flags & FLAG_INVERSE != 0 {
            out.push_str(";7");
        }
        if self.flags & FLAG_STRIKETHROUGH != 0 {
            out.push_str(";9");
        }
        match *self.fg {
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
        match *self.bg {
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
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast;

    use super::*;
    use crate::emulator::TerminalEmulator;
    use crate::pty::PtyInputWriter;

    fn make_emulator(cols: u16, rows: u16) -> TerminalEmulator {
        let (tx, _rx) = broadcast::channel(16);
        TerminalEmulator::new(
            cols,
            rows,
            PtyInputWriter::new(Box::new(std::io::sink())),
            tx,
        )
    }

    #[test]
    fn capture_supports_negative_scrollback_range_ansi_join_and_alt_screen() {
        let mut emu = make_emulator(10, 3);
        emu.advance_term_only(b"line0\r\nline1\r\nline2\r\nline3\r\nline4");

        let history = CaptureOptions {
            start_line: Some(-2),
            end_line: Some(0),
            ..Default::default()
        }
        .capture(&emu)
        .unwrap();
        assert_eq!(history, "line0\nline1\nline2");

        let mut wrap_emu = make_emulator(6, 4);
        wrap_emu.advance_term_only(b"abcdefghij\r\nnext");
        let joined = CaptureOptions {
            start_line: Some(0),
            end_line: Some(2),
            join_lines: true,
            ..Default::default()
        }
        .capture(&wrap_emu)
        .unwrap();
        assert_eq!(joined, "abcdefghij\nnext");

        let mut ansi_emu = make_emulator(20, 2);
        ansi_emu.advance_term_only(b"\x1b[1;31merr\x1b[0m ok");
        let styled = CaptureOptions {
            start_line: Some(0),
            end_line: Some(0),
            escape_sequences: true,
            ..Default::default()
        }
        .capture(&ansi_emu)
        .unwrap();
        assert!(
            styled.contains("\x1b[0;1;31merr\x1b[0m ok"),
            "got: {styled:?}"
        );

        assert!(
            CaptureOptions {
                alternate_screen: true,
                ..Default::default()
            }
            .capture(&ansi_emu)
            .is_err()
        );
        ansi_emu.advance_term_only(b"\x1b[?1049h\x1b[Halt-view");
        let alt = CaptureOptions {
            start_line: Some(0),
            end_line: Some(0),
            alternate_screen: true,
            ..Default::default()
        }
        .capture(&ansi_emu)
        .unwrap();
        assert_eq!(alt, "alt-view");
    }

    #[test]
    fn capture_applies_viewport_offset_and_preserves_indexed_256_colors() {
        let mut emu = make_emulator(12, 3);
        emu.advance_term_only(b"row0\r\nrow1\r\nrow2\r\nrow3\r\nrow4");
        emu.scroll_display(2);
        let scrolled = CaptureOptions {
            escape_sequences: true,
            ..Default::default()
        }
        .capture(&emu)
        .unwrap();
        assert_eq!(scrolled, "row0\nrow1\nrow2");

        let mut indexed = make_emulator(12, 2);
        indexed.advance_term_only(b"\x1b[38;5;52mX\x1b[0m");
        let styled = CaptureOptions {
            start_line: Some(0),
            end_line: Some(0),
            escape_sequences: true,
            ..Default::default()
        }
        .capture(&indexed)
        .unwrap();
        assert_eq!(styled, "\x1b[0;38;5;52mX\x1b[0m");
    }
}
