use std::io::{self, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Component;
use vmux_ecs::time::Clock;

use super::preferences::DxThemePrefs;
use crate::environment::Environment;
use crate::platform::RawTerminal;
use crate::tui_render::CockpitInput;
use crate::tui_theme::ThemePreset;

pub(crate) struct TerminalProbe {
    pub(crate) interactive: bool,
    pub(crate) color: bool,
    pub(crate) width: u16,
    pub(crate) theme: ThemePreset,
}

impl From<&Environment> for TerminalProbe {
    fn from(env: &Environment) -> Self {
        let stdout_tty = io::stdout().is_terminal();
        let stderr_tty = io::stderr().is_terminal();
        let stdin_tty = io::stdin().is_terminal();
        let ci = env.get("CI").is_some_and(|value| !value.is_empty());
        let dumb = env.get("TERM").is_some_and(|value| value == "dumb");
        let disabled = env
            .get("VMUX_NO_TUI")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        let interactive = stdout_tty && stderr_tty && stdin_tty && !ci && !dumb && !disabled;
        let color = interactive && env.get("NO_COLOR").is_none();
        let width = if stderr_tty {
            crate::platform::TerminalSize::from(()).0.0
        } else {
            80
        };
        let theme = DxThemePrefs::new(env).load();
        Self {
            interactive,
            color,
            width,
            theme,
        }
    }
}

impl TerminalProbe {
    pub(crate) fn current() -> Self {
        Self::from(&Environment::current())
    }
}

#[derive(Component, Default)]
pub(crate) struct LiveWriter {
    pub(super) transient_lines: usize,
    pub(super) last_transient: String,
    pub(super) ticker_stop: Option<Arc<AtomicBool>>,
}

impl Drop for LiveWriter {
    fn drop(&mut self) {
        if let Some(stop) = self.ticker_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if self.transient_lines > 0 {
            let mut stderr = io::stderr().lock();
            if self.transient_lines > 1 {
                let _ = write!(stderr, "\x1b[{}A", self.transient_lines - 1);
            }
            let _ = stderr.write_all(b"\r\x1b[J\x1b[?25h");
            let _ = stderr.flush();
            self.transient_lines = 0;
            self.last_transient.clear();
        }
    }
}

pub(super) struct RawTerminalGuard {
    terminal: Option<RawTerminal>,
    alt_screen: bool,
}

impl TryFrom<bool> for RawTerminalGuard {
    type Error = io::Error;

    fn try_from(alt_screen: bool) -> io::Result<Self> {
        let terminal = crate::platform::EnteredRawTerminal::try_from(()).map(|value| value.0)?;
        let mut stderr = io::stderr().lock();
        if alt_screen {
            let _ = stderr.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
        } else {
            let _ = stderr.write_all(b"\x1b[?25l");
        }
        let _ = stderr.flush();
        Ok(Self {
            terminal: Some(terminal),
            alt_screen,
        })
    }
}

impl Drop for RawTerminalGuard {
    fn drop(&mut self) {
        self.terminal.take();
        let mut stderr = io::stderr().lock();
        if self.alt_screen {
            let _ = stderr.write_all(b"\x1b[?25h\x1b[?1049l");
        } else {
            let _ = stderr.write_all(b"\x1b[?25h");
        }
        let _ = stderr.flush();
    }
}

struct EscapeSequence<'a>(&'a [u8]);

impl From<EscapeSequence<'_>> for (usize, Option<CockpitInput>) {
    fn from(sequence: EscapeSequence<'_>) -> Self {
        let bytes = sequence.0;
        if bytes.starts_with(b"\x1b[111;5u") {
            return (8, Some(CockpitInput::ToggleExpand));
        }
        if bytes.starts_with(b"\x1b[27;5;111~") {
            return (11, Some(CockpitInput::ToggleExpand));
        }
        match bytes {
            [0x1b, b'[' | b'O', b'A', ..] => (3, Some(CockpitInput::Up)),
            [0x1b, b'[' | b'O', b'B', ..] => (3, Some(CockpitInput::Down)),
            [0x1b, b'[' | b'O', b'C', ..] => (3, Some(CockpitInput::Right)),
            [0x1b, b'[' | b'O', b'D', ..] => (3, Some(CockpitInput::Left)),
            [0x1b, b'O', _, ..] => (3, None),
            [0x1b, b'[', rest @ ..] => {
                let consumed = rest
                    .iter()
                    .position(|&b| (0x40..=0x7e).contains(&b))
                    .map(|idx| idx + 3)
                    .unwrap_or(bytes.len());
                (consumed, None)
            }
            [0x02, ..] => (1, Some(CockpitInput::Leader)),
            [0x0f, ..] => (1, Some(CockpitInput::ToggleExpand)),
            [0x03, ..] => (1, Some(CockpitInput::Interrupt)),
            [b'k' | b'K', ..] => (1, Some(CockpitInput::Up)),
            [b'j' | b'J', ..] => (1, Some(CockpitInput::Down)),
            [b'l' | b'L', ..] => (1, Some(CockpitInput::Right)),
            [b'h' | b'H', ..] => (1, Some(CockpitInput::Left)),
            [b'\t', ..] => (1, Some(CockpitInput::Tab)),
            [b'o' | b'O', ..] => (1, Some(CockpitInput::NextPane)),
            [b'f' | b'F', ..] => (1, Some(CockpitInput::ToggleFollow)),
            [b'z' | b'Z', ..] => (1, Some(CockpitInput::ZoomPane)),
            [b's' | b'S', ..] => (1, Some(CockpitInput::ToggleSidebar)),
            [b'1', ..] => (1, Some(CockpitInput::FocusSpaces)),
            [b'2', ..] => (1, Some(CockpitInput::FocusActions)),
            [b'3', ..] => (1, Some(CockpitInput::FocusThemes)),
            [b'p' | b'P', ..] => (1, Some(CockpitInput::Profile)),
            [b't', ..] => (1, Some(CockpitInput::ThemeNext)),
            [b'T', ..] => (1, Some(CockpitInput::ThemePrev)),
            [b'\r' | b'\n', ..] => (1, Some(CockpitInput::Enter)),
            [b'y' | b'Y', ..] => (1, Some(CockpitInput::ConfirmYes)),
            [b'n' | b'N', ..] => (1, Some(CockpitInput::ConfirmNo)),
            [0x1b, ..] => (1, Some(CockpitInput::Escape)),
            [b'q' | b'Q', ..] => (1, Some(CockpitInput::Quit)),
            _ => (1, None),
        }
    }
}

pub(crate) struct KeyReader {
    pub(crate) pending: Vec<u8>,
    pending_since: Option<Instant>,
}

impl Iterator for KeyReader {
    type Item = CockpitInput;

    fn next(&mut self) -> Option<Self::Item> {
        while !self.pending.is_empty() {
            let bytes = self.pending.as_slice();
            let incomplete = if bytes[0] != 0x1b {
                false
            } else if bytes.len() == 1 {
                true
            } else if bytes[1] == b'O' {
                bytes.len() == 2
            } else if bytes[1] == b'[' {
                bytes.len() == 2
                    || (!bytes[2..].iter().any(|&b| (0x40..=0x7e).contains(&b)) && bytes.len() < 32)
            } else {
                false
            };
            if incomplete {
                return None;
            }
            let (consumed, decoded) = <(usize, Option<CockpitInput>)>::from(EscapeSequence(bytes));
            self.pending.drain(..consumed);
            if let Some(input) = decoded {
                return Some(input);
            }
        }
        None
    }
}

impl TryFrom<&mut KeyReader> for Vec<CockpitInput> {
    type Error = io::Error;

    fn try_from(reader: &mut KeyReader) -> io::Result<Self> {
        let clock = Clock::real();
        let mut out = Self::new();
        out.extend(&mut *reader);
        loop {
            let mut buffer = [0u8; 64];
            let Some(count) = crate::platform::StdinNonblockingRead::try_from(&mut buffer[..])
                .map(|value| value.0)?
            else {
                break;
            };
            if count == 0 {
                break;
            }
            let remaining = 256usize.saturating_sub(reader.pending.len());
            reader
                .pending
                .extend_from_slice(&buffer[..count.min(remaining)]);
            reader.pending_since = Some(clock.now());
            out.extend(&mut *reader);
        }
        if !reader.pending.is_empty()
            && reader.pending_since.is_some_and(|since| {
                clock.now().saturating_duration_since(since) >= Duration::from_millis(25)
            })
        {
            while !reader.pending.is_empty() {
                let (consumed, decoded) =
                    <(usize, Option<CockpitInput>)>::from(EscapeSequence(&reader.pending));
                reader.pending.drain(..consumed);
                if let Some(input) = decoded {
                    out.push(input);
                }
            }
        }
        if reader.pending.is_empty() {
            reader.pending_since = None;
        }
        Ok(out)
    }
}

impl KeyReader {
    pub(crate) fn new() -> Self {
        Self {
            pending: Vec::new(),
            pending_since: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn take_one(&mut self, flush: bool) -> Option<CockpitInput> {
        if !flush {
            return self.next();
        }
        while !self.pending.is_empty() {
            let (consumed, decoded) =
                <(usize, Option<CockpitInput>)>::from(EscapeSequence(&self.pending));
            self.pending.drain(..consumed);
            if let Some(input) = decoded {
                return Some(input);
            }
        }
        None
    }
}

pub(crate) struct RawTerminalSession {
    pub(super) guard: Option<RawTerminalGuard>,
    pub(super) alt_screen: bool,
    pub(super) reader: KeyReader,
    pub(super) last_frame: String,
    pub(super) inline_lines: usize,
    pub(super) poller_stop: Option<Arc<AtomicBool>>,
}

impl Default for RawTerminalSession {
    fn default() -> Self {
        Self {
            guard: None,
            alt_screen: false,
            reader: KeyReader::new(),
            last_frame: String::new(),
            inline_lines: 0,
            poller_stop: None,
        }
    }
}

impl Drop for RawTerminalSession {
    fn drop(&mut self) {
        if let Some(stop) = self.poller_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if self.inline_lines > 0 {
            let _ = FrameOutput::from((self.inline_lines, false));
            self.inline_lines = 0;
        }
        self.guard = None;
        self.last_frame.clear();
        self.reader = KeyReader::new();
    }
}

pub(super) struct FrameOutput(pub(super) usize);

impl From<(&str, usize, bool)> for FrameOutput {
    fn from((content, previous_lines, transient): (&str, usize, bool)) -> Self {
        let mut out = if transient {
            String::from("\x1b[?2026h")
        } else {
            let mut buf = String::with_capacity(content.len() + 64);
            buf.push_str("\x1b[?2026h");
            buf
        };
        let mut count = 0usize;
        if transient {
            if previous_lines == 0 {
                out.push_str("\x1b[?25l");
            } else {
                if previous_lines > 1 {
                    out.push_str(&format!("\x1b[{}A", previous_lines - 1));
                }
                out.push('\r');
            }
            for (index, line) in content.split('\n').enumerate() {
                if index > 0 {
                    out.push('\n');
                }
                out.push_str(line);
                out.push_str("\x1b[K");
                count += 1;
            }
        } else {
            if previous_lines > 0 {
                out.push_str(&format!("\r\x1b[{previous_lines}A"));
            }
            for line in content.lines() {
                out.push('\r');
                out.push_str(line);
                out.push_str("\x1b[K\n");
                count += 1;
            }
        }
        if count < previous_lines {
            out.push_str("\x1b[J");
        }
        out.push_str("\x1b[?2026l");
        let _ = Self::from((out.as_str(), false));
        Self(count)
    }
}

impl From<&str> for FrameOutput {
    fn from(frame: &str) -> Self {
        let mut out = String::with_capacity(frame.len() + 64);
        out.push_str("\x1b[?2026h\x1b[H");
        for (index, line) in frame.split('\n').enumerate() {
            if index > 0 {
                out.push_str("\r\n");
            }
            out.push_str(line);
            out.push_str("\x1b[K");
        }
        out.push_str("\x1b[J\x1b[?2026l");
        Self::from((out.as_str(), false))
    }
}

impl From<(&str, bool)> for FrameOutput {
    fn from((text, stdout_target): (&str, bool)) -> Self {
        if stdout_target {
            let mut stdout = io::stdout().lock();
            let _ = stdout
                .write_all(text.as_bytes())
                .and_then(|()| stdout.flush());
        } else {
            let mut stderr = io::stderr().lock();
            let _ = stderr.write_all(text.as_bytes());
            let _ = stderr.flush();
        }
        Self(0)
    }
}

impl From<(usize, bool)> for FrameOutput {
    fn from((lines, transient): (usize, bool)) -> Self {
        let out = if transient {
            let mut buf = String::new();
            if lines > 1 {
                buf.push_str(&format!("\x1b[{}A", lines - 1));
            }
            buf.push_str("\r\x1b[J\x1b[?25h");
            buf
        } else {
            format!("\r\x1b[{lines}A\x1b[J")
        };
        Self::from((out.as_str(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ss3_function_keys_are_consumed_without_triggering_commands() {
        for seq in [b"\x1bOP".as_slice(), b"\x1bOQ", b"\x1bOR", b"\x1bOS"] {
            assert_eq!(
                <(usize, Option<CockpitInput>)>::from(EscapeSequence(seq)),
                (3, None)
            );
        }
        assert_eq!(
            <(usize, Option<CockpitInput>)>::from(EscapeSequence(b"\x1bOA")),
            (3, Some(CockpitInput::Up))
        );
        assert_eq!(
            <(usize, Option<CockpitInput>)>::from(EscapeSequence(b"\x1bq")),
            (1, Some(CockpitInput::Escape))
        );
    }
}
