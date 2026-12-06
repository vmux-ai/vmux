use std::env;
use std::io::{self, IsTerminal, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::Resource;
use vmux_tui_dom::{ThemePreset, ThemeStore};

use crate::tui_render::CockpitInput;

pub(crate) struct Terminal;

impl Terminal {
    pub(crate) fn probe() -> (bool, bool, u16, ThemePreset) {
        let stdout_tty = io::stdout().is_terminal();
        let stderr_tty = io::stderr().is_terminal();
        let stdin_tty = io::stdin().is_terminal();
        let ci = env::var_os("CI").is_some_and(|value| !value.is_empty());
        let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
        let disabled = env::var_os("VMUX_NO_TUI")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        let interactive = stdout_tty && stderr_tty && stdin_tty && !ci && !dumb && !disabled;
        let color = interactive && env::var_os("NO_COLOR").is_none();
        let width = if stderr_tty { Self::size().0 } else { 80 };
        let theme = ThemeStore::load();
        (interactive, color, width, theme)
    }

    pub(crate) fn home_dir() -> Option<std::path::PathBuf> {
        env::var_os("HOME").map(std::path::PathBuf::from)
    }

    pub(crate) fn in_vmux_layout() -> bool {
        env::var_os("VMUX_PROCESS_ID").is_some_and(|v| !v.is_empty())
    }

    pub(crate) fn size() -> (u16, u16) {
        let mut size = libc::winsize {
            ws_row: 0,
            ws_col: 0,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let status = unsafe { libc::ioctl(libc::STDERR_FILENO, libc::TIOCGWINSZ, &mut size) };
        if status == 0 && size.ws_col > 0 && size.ws_row > 0 {
            (size.ws_col, size.ws_row)
        } else {
            (80, 24)
        }
    }
}

pub(crate) struct LiveWriter {
    transient_lines: usize,
    last_transient: String,
    ticker_stop: Option<Arc<AtomicBool>>,
}

impl LiveWriter {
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
        let mut out = String::from("\x1b[?2026h");
        if self.transient_lines == 0 {
            out.push_str("\x1b[?25l");
        } else {
            if self.transient_lines > 1 {
                out.push_str(&format!("\x1b[{}A", self.transient_lines - 1));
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
        if count < self.transient_lines {
            out.push_str("\x1b[J");
        }
        out.push_str("\x1b[?2026l");
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(out.as_bytes());
        let _ = stderr.flush();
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
    original: libc::termios,
    alt_screen: bool,
}

impl RawTerminalGuard {
    fn enter(alt_screen: bool) -> io::Result<Self> {
        let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = original;
        raw.c_iflag &= !libc::IXON;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut stderr = io::stderr().lock();
        if alt_screen {
            let _ = stderr.write_all(b"\x1b[?1049h\x1b[2J\x1b[H\x1b[?25l");
        } else {
            let _ = stderr.write_all(b"\x1b[?25l");
        }
        let _ = stderr.flush();
        Ok(Self {
            original,
            alt_screen,
        })
    }
}

impl Drop for RawTerminalGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
        let mut stderr = io::stderr().lock();
        if self.alt_screen {
            let _ = stderr.write_all(b"\x1b[?25h\x1b[?1049l");
        } else {
            let _ = stderr.write_all(b"\x1b[?25h");
        }
        let _ = stderr.flush();
    }
}

pub(super) struct KeyReader {
    pub(super) pending: Vec<u8>,
    pending_since: Option<Instant>,
}

impl KeyReader {
    pub(super) fn new() -> Self {
        Self {
            pending: Vec::new(),
            pending_since: None,
        }
    }

    fn drain(&mut self) -> io::Result<Vec<CockpitInput>> {
        let mut out = Vec::new();
        while let Some(input) = self.take_one(false) {
            out.push(input);
        }
        loop {
            let mut pollfd = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pollfd, 1, 0) };
            if ready <= 0 || (pollfd.revents & libc::POLLIN) == 0 {
                break;
            }
            let mut buffer = [0u8; 64];
            let count = unsafe {
                libc::read(
                    libc::STDIN_FILENO,
                    buffer.as_mut_ptr().cast::<libc::c_void>(),
                    buffer.len(),
                )
            };
            if count < 0 {
                let error = io::Error::last_os_error();
                if matches!(
                    error.kind(),
                    io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
                ) {
                    break;
                }
                return Err(error);
            }
            if count == 0 {
                break;
            }
            let remaining = 256usize.saturating_sub(self.pending.len());
            self.pending
                .extend_from_slice(&buffer[..(count as usize).min(remaining)]);
            self.pending_since = Some(Instant::now());
            while let Some(input) = self.take_one(false) {
                out.push(input);
            }
        }
        if !self.pending.is_empty()
            && self
                .pending_since
                .is_some_and(|since| since.elapsed() >= Duration::from_millis(25))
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

    fn is_incomplete_escape(bytes: &[u8]) -> bool {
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

    pub(super) fn take_one(&mut self, flush: bool) -> Option<CockpitInput> {
        while !self.pending.is_empty() {
            if !flush && Self::is_incomplete_escape(&self.pending) {
                return None;
            }
            let (consumed, decoded) = Self::decode_prefix(&self.pending);
            self.pending.drain(..consumed);
            if let Some(input) = decoded {
                return Some(input);
            }
        }
        None
    }

    pub(super) fn decode_prefix(bytes: &[u8]) -> (usize, Option<CockpitInput>) {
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

#[derive(Resource)]
pub(crate) struct TerminalSession {
    guard: Option<RawTerminalGuard>,
    alt_screen: bool,
    reader: KeyReader,
    last_frame: String,
    inline_lines: usize,
    poller_stop: Option<Arc<AtomicBool>>,
}

impl Default for TerminalSession {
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

impl TerminalSession {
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
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(out.as_bytes());
        let _ = stderr.flush();
        self.last_frame = frame.to_owned();
    }

    pub(crate) fn flush_inline(&mut self, card: &str) {
        if card == self.last_frame {
            return;
        }
        let mut out = String::with_capacity(card.len() + 64);
        out.push_str("\x1b[?2026h");
        if self.inline_lines > 0 {
            out.push_str(&format!("\r\x1b[{}A", self.inline_lines));
        }
        let mut count = 0usize;
        for line in card.lines() {
            out.push('\r');
            out.push_str(line);
            out.push_str("\x1b[K\n");
            count += 1;
        }
        if count < self.inline_lines {
            out.push_str("\x1b[J");
        }
        out.push_str("\x1b[?2026l");
        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(out.as_bytes());
        let _ = stderr.flush();
        self.inline_lines = count;
        self.last_frame = card.to_owned();
    }

    fn start_poller(&mut self, wake: Waker) {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        self.poller_stop = Some(stop);
        bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
            .spawn(async move {
                while !flag.load(Ordering::Acquire) {
                    let mut pfd = libc::pollfd {
                        fd: libc::STDIN_FILENO,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let _ = unsafe { libc::poll(&mut pfd, 1, 80) };
                    if flag.load(Ordering::Acquire) {
                        break;
                    }
                    wake.wake_by_ref();
                    if (pfd.revents & libc::POLLIN) != 0 {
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

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.deactivate();
    }
}
