use std::env;
use std::io::{self, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use std::thread;
use std::time::{Duration, Instant};

use vmux_ecs::time::Clock;
use vmux_tui_dom::{ThemePreset, ThemeStore};

use crate::platform::{DxPlatform, Host, RawTerminal};
use crate::tui_render::CockpitInput;

pub(crate) struct LiveWriter {
    transient_lines: usize,
    last_transient: String,
    ticker_stop: Option<Arc<AtomicBool>>,
}

impl LiveWriter {
    pub(crate) fn probe_terminal() -> (bool, bool, u16, ThemePreset) {
        let stdout_tty = io::stdout().is_terminal();
        let stderr_tty = io::stderr().is_terminal();
        let stdin_tty = io::stdin().is_terminal();
        let ci = env::var_os("CI").is_some_and(|value| !value.is_empty());
        let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
        let disabled = env::var_os("VMUX_NO_TUI")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        let interactive = stdout_tty && stderr_tty && stdin_tty && !ci && !dumb && !disabled;
        let color = interactive && env::var_os("NO_COLOR").is_none();
        let width = if stderr_tty {
            Host::terminal_size().0
        } else {
            80
        };
        let theme = ThemeStore::load();
        (interactive, color, width, theme)
    }

    pub(crate) fn new() -> Self {
        Self {
            transient_lines: 0,
            last_transient: String::new(),
            ticker_stop: None,
        }
    }

    pub(crate) fn write_block(&mut self, text: &str) {
        self.clear_transient();
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(text.as_bytes());
        let _ = stderr.flush();
    }

    pub(crate) fn write_stdout(&mut self, text: &str) {
        self.clear_transient();
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

    pub(crate) fn write_stderr(&mut self, text: &str) {
        self.clear_transient();
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(text.as_bytes());
        let _ = stderr.flush();
    }

    pub(crate) fn draw_transient(&mut self, block: &str) {
        if self.transient_lines > 0 && block == self.last_transient {
            return;
        }
        let count = FrameOutput::write_transient(block, self.transient_lines);
        self.transient_lines = count.max(1);
        self.last_transient = block.to_owned();
    }

    pub(crate) fn clear_transient(&mut self) {
        if self.transient_lines == 0 {
            return;
        }
        let mut stderr = io::stderr().lock();
        if self.transient_lines > 1 {
            let _ = write!(stderr, "\x1b[{}A", self.transient_lines - 1);
        }
        let _ = stderr.write_all(b"\r\x1b[J\x1b[?25h");
        let _ = stderr.flush();
        self.transient_lines = 0;
        self.last_transient.clear();
    }

    pub(crate) fn start_ticker(&mut self, wake: Waker) {
        if self.ticker_stop.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        self.ticker_stop = Some(stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(90));
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    wake.wake_by_ref();
                }
            })
            .detach();
    }

    pub(crate) fn stop_ticker(&mut self) {
        if let Some(stop) = self.ticker_stop.take() {
            stop.store(true, Ordering::Release);
        }
    }
}

impl Drop for LiveWriter {
    fn drop(&mut self) {
        self.stop_ticker();
        self.clear_transient();
    }
}

struct RawTerminalGuard {
    terminal: Option<RawTerminal>,
    alt_screen: bool,
}

impl RawTerminalGuard {
    fn enter(alt_screen: bool) -> io::Result<Self> {
        let terminal = Host::enter_raw_terminal()?;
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

impl EscapeSequence<'_> {
    fn incomplete(self) -> bool {
        let bytes = self.0;
        if bytes.is_empty() || bytes[0] != 0x1b {
            return false;
        }
        if bytes.len() == 1 {
            return true;
        }
        if bytes[1] == b'O' {
            return bytes.len() == 2;
        }
        if bytes[1] == b'[' {
            if bytes.len() == 2 {
                return true;
            }
            return !bytes[2..].iter().any(|&b| (0x40..=0x7e).contains(&b)) && bytes.len() < 32;
        }
        false
    }

    fn parse(self) -> (usize, Option<CockpitInput>) {
        let bytes = self.0;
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

impl KeyReader {
    pub(crate) fn new() -> Self {
        Self {
            pending: Vec::new(),
            pending_since: None,
        }
    }

    fn drain(&mut self) -> io::Result<Vec<CockpitInput>> {
        let clock = Clock::real();
        let mut out = Vec::new();
        while let Some(input) = self.take_one(false) {
            out.push(input);
        }
        loop {
            let mut buffer = [0u8; 64];
            let Some(count) = Host::read_stdin_nonblocking(&mut buffer)? else {
                break;
            };
            if count == 0 {
                break;
            }
            let remaining = 256usize.saturating_sub(self.pending.len());
            self.pending
                .extend_from_slice(&buffer[..count.min(remaining)]);
            self.pending_since = Some(clock.now());
            while let Some(input) = self.take_one(false) {
                out.push(input);
            }
        }
        if !self.pending.is_empty()
            && self.pending_since.is_some_and(|since| {
                clock.now().saturating_duration_since(since) >= Duration::from_millis(25)
            })
        {
            while let Some(input) = self.take_one(true) {
                out.push(input);
            }
        }
        if self.pending.is_empty() {
            self.pending_since = None;
        }
        Ok(out)
    }

    pub(crate) fn take_one(&mut self, flush: bool) -> Option<CockpitInput> {
        while !self.pending.is_empty() {
            if !flush && EscapeSequence(&self.pending).incomplete() {
                return None;
            }
            let (consumed, decoded) = EscapeSequence(&self.pending).parse();
            self.pending.drain(..consumed);
            if let Some(input) = decoded {
                return Some(input);
            }
        }
        None
    }
}

pub(crate) struct RawTerminalSession {
    guard: Option<RawTerminalGuard>,
    alt_screen: bool,
    reader: KeyReader,
    last_frame: String,
    inline_lines: usize,
    poller_stop: Option<Arc<AtomicBool>>,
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

impl RawTerminalSession {
    pub(crate) fn ensure_active(&mut self, alt_screen: bool, wake: Waker) -> io::Result<()> {
        if self.guard.is_some() && self.alt_screen == alt_screen {
            return Ok(());
        }
        self.deactivate();
        let guard = RawTerminalGuard::enter(alt_screen)?;
        self.guard = Some(guard);
        self.alt_screen = alt_screen;
        self.start_poller(wake);
        Ok(())
    }

    pub(crate) fn deactivate(&mut self) {
        if let Some(stop) = self.poller_stop.take() {
            stop.store(true, Ordering::Release);
        }
        if self.inline_lines > 0 {
            Self::erase_lines(self.inline_lines);
            self.inline_lines = 0;
        }
        self.guard = None;
        self.last_frame.clear();
        self.reader = KeyReader::new();
    }

    pub(crate) fn poll_keys(&mut self) -> io::Result<Vec<CockpitInput>> {
        if self.guard.is_none() {
            return Ok(Vec::new());
        }
        self.reader.drain()
    }

    pub(crate) fn flush_screen(&mut self, frame: &str) {
        if frame == self.last_frame {
            return;
        }
        FrameOutput::write_screen(frame);
        self.last_frame = frame.to_owned();
    }

    pub(crate) fn flush_inline(&mut self, card: &str) {
        if card == self.last_frame {
            return;
        }
        self.inline_lines = FrameOutput::write_inline(card, self.inline_lines);
        self.last_frame = card.to_owned();
    }

    fn start_poller(&mut self, wake: Waker) {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        self.poller_stop = Some(stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    let ready = Host::poll_stdin_ready(80);
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    wake.wake_by_ref();
                    if ready {
                        thread::sleep(Duration::from_millis(8));
                    }
                }
            })
            .detach();
    }

    fn erase_lines(lines: usize) {
        if lines == 0 {
            return;
        }
        let mut stderr = io::stderr().lock();
        let _ = write!(stderr, "\r\x1b[{lines}A\x1b[J");
        let _ = stderr.flush();
    }
}

struct FrameOutput(String);

impl FrameOutput {
    fn write_transient(block: &str, previous_lines: usize) -> usize {
        let mut out = String::from("\x1b[?2026h");
        if previous_lines == 0 {
            out.push_str("\x1b[?25l");
        } else {
            if previous_lines > 1 {
                out.push_str(&format!("\x1b[{}A", previous_lines - 1));
            }
            out.push('\r');
        }
        let mut count = 0usize;
        for (index, line) in block.split('\n').enumerate() {
            if index > 0 {
                out.push('\n');
            }
            out.push_str(line);
            out.push_str("\x1b[K");
            count += 1;
        }
        if count < previous_lines {
            out.push_str("\x1b[J");
        }
        out.push_str("\x1b[?2026l");
        Self(out).flush();
        count
    }

    fn write_screen(frame: &str) {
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
        Self(out).flush();
    }

    fn write_inline(card: &str, previous_lines: usize) -> usize {
        let mut out = String::with_capacity(card.len() + 64);
        out.push_str("\x1b[?2026h");
        if previous_lines > 0 {
            out.push_str(&format!("\r\x1b[{previous_lines}A"));
        }
        let mut count = 0usize;
        for line in card.lines() {
            out.push('\r');
            out.push_str(line);
            out.push_str("\x1b[K\n");
            count += 1;
        }
        if count < previous_lines {
            out.push_str("\x1b[J");
        }
        out.push_str("\x1b[?2026l");
        Self(out).flush();
        count
    }

    fn flush(self) {
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(self.0.as_bytes());
        let _ = stderr.flush();
    }
}

impl Drop for RawTerminalSession {
    fn drop(&mut self) {
        self.deactivate();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ss3_function_keys_are_consumed_without_triggering_commands() {
        for seq in [b"\x1bOP".as_slice(), b"\x1bOQ", b"\x1bOR", b"\x1bOS"] {
            assert_eq!(EscapeSequence(seq).parse(), (3, None));
        }
        assert_eq!(
            EscapeSequence(b"\x1bOA").parse(),
            (3, Some(CockpitInput::Up))
        );
        assert_eq!(
            EscapeSequence(b"\x1bq").parse(),
            (1, Some(CockpitInput::Escape))
        );
    }
}
