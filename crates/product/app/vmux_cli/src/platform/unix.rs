use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

#[cfg(not(feature = "runtime"))]
use vmux_tui_dom::theme::ThemePreset;
use vmux_tui_dom::theme::{Rgb, Theme};

use super::{CliEnvConfig, CliPlatform};

pub(super) struct UnixPlatform;

impl CliPlatform for UnixPlatform {
    fn select_interactive(label: &str, values: &[String]) -> Option<Result<String, String>> {
        RawSelector::new(label, values).run().ok()
    }

    fn apply_nonblocking_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NONBLOCK);
    }

    fn open_app(_env: &CliEnvConfig) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "launching the Vmux app is not supported on this platform yet",
        ))
    }
}

struct RawModeGuard {
    fd: libc::c_int,
    original: libc::termios,
}

impl RawModeGuard {
    fn new(fd: libc::c_int) -> io::Result<Self> {
        let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
        let rc = unsafe { libc::tcgetattr(fd, original.as_mut_ptr()) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        let original = unsafe { original.assume_init() };
        let mut raw = original;
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 1;
        raw.c_cc[libc::VTIME] = 0;
        let rc = unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) };
        if rc != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { fd, original })
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(self.fd, libc::TCSANOW, &self.original);
        }
    }
}

struct SelectorView<'a> {
    label: &'a str,
    values: &'a [String],
    accent: String,
    primary: String,
    muted: String,
}

impl<'a> SelectorView<'a> {
    fn new(label: &'a str, values: &'a [String]) -> Self {
        #[cfg(feature = "runtime")]
        let preset = vmux_tui::ThemeStore::load();
        #[cfg(not(feature = "runtime"))]
        let preset = ThemePreset::default();
        let palette = Theme::new(preset, false).palette();
        let ansi = |c: Rgb| format!("\x1b[38;2;{};{};{}m", c.0, c.1, c.2);
        Self {
            label,
            values,
            accent: ansi(palette.accent),
            primary: ansi(palette.primary),
            muted: ansi(palette.muted),
        }
    }

    fn header(&self, out: &mut impl Write) -> io::Result<()> {
        writeln!(
            out,
            "{}?\x1b[0m {} {}(↑/↓ to move, Enter to select, Esc to cancel)\x1b[0m",
            self.accent, self.label, self.muted
        )
    }

    fn draw(&self, out: &mut impl Write, selected: usize, rewind: bool) -> io::Result<()> {
        if rewind {
            write!(out, "\x1b[{}A", self.values.len())?;
        }
        for (idx, item) in self.values.iter().enumerate() {
            if idx == selected {
                writeln!(out, "\x1b[2K  {}❯ {item}\x1b[0m", self.primary)?;
            } else {
                writeln!(out, "\x1b[2K    {}{item}\x1b[0m", self.muted)?;
            }
        }
        out.flush()
    }

    fn finish(&self, out: &mut impl Write, chosen: Option<&str>) -> io::Result<()> {
        write!(out, "\x1b[{}A", self.values.len())?;
        for _ in self.values {
            writeln!(out, "\x1b[2K")?;
        }
        write!(out, "\x1b[{}A", self.values.len())?;
        if let Some(chosen) = chosen {
            writeln!(
                out,
                "\x1b[1A\x1b[2K{}✓\x1b[0m {}: {}{chosen}\x1b[0m",
                self.primary, self.label, self.primary
            )?;
        }
        out.flush()
    }
}

#[derive(Clone, Copy)]
struct EscapeReader(libc::c_int);

impl EscapeReader {
    fn read_byte(self) -> io::Result<Option<u8>> {
        let mut byte = 0u8;
        loop {
            let rc = unsafe { libc::read(self.0, (&raw mut byte).cast::<libc::c_void>(), 1) };
            if rc == 1 {
                return Ok(Some(byte));
            }
            if rc == 0 {
                return Ok(None);
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }

    fn poll_readable(self, timeout_ms: libc::c_int) -> bool {
        let mut pfd = libc::pollfd {
            fd: self.0,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        rc > 0 && (pfd.revents & (libc::POLLIN | libc::POLLHUP)) != 0
    }

    fn read_escape(self) -> Option<i8> {
        if !self.poll_readable(35) {
            return None;
        }
        let prefix = self.read_byte().ok()??;
        if !matches!(prefix, b'[' | b'O') {
            return Some(0);
        }
        let mut seq = Vec::with_capacity(8);
        for _ in 0..16 {
            if !self.poll_readable(15) {
                break;
            }
            let Some(byte) = self.read_byte().ok()? else {
                break;
            };
            seq.push(byte);
            if (0x40..=0x7e).contains(&byte) {
                break;
            }
        }
        match seq.as_slice() {
            [b'A'] => Some(-1),
            [b'B'] => Some(1),
            _ => Some(0),
        }
    }
}

struct RawSelector<'a> {
    view: SelectorView<'a>,
}

impl<'a> RawSelector<'a> {
    fn new(label: &'a str, values: &'a [String]) -> Self {
        Self {
            view: SelectorView::new(label, values),
        }
    }

    fn run(&self) -> io::Result<Result<String, String>> {
        let stdin = io::stdin();
        let fd = stdin.as_raw_fd();
        let mut stderr = io::stderr().lock();
        let _guard = RawModeGuard::new(fd)?;
        let len = self.view.values.len();
        let mut selected = 0usize;
        self.view.header(&mut stderr)?;
        self.view.draw(&mut stderr, selected, false)?;
        let reader = EscapeReader(fd);
        loop {
            let Some(byte) = reader.read_byte()? else {
                return Ok(Err("prompt canceled".into()));
            };
            match byte {
                b'\r' | b'\n' => {
                    let chosen = self.view.values[selected].clone();
                    self.view.finish(&mut stderr, Some(&chosen))?;
                    return Ok(Ok(chosen));
                }
                3 | 4 | b'q' => {
                    self.view.finish(&mut stderr, None)?;
                    return Ok(Err("prompt canceled".into()));
                }
                b'k' => {
                    selected = (selected + len - 1) % len;
                    self.view.draw(&mut stderr, selected, true)?;
                }
                b'j' => {
                    selected = (selected + 1) % len;
                    self.view.draw(&mut stderr, selected, true)?;
                }
                b'1'..=b'9' => {
                    let idx = usize::from(byte - b'1');
                    if idx < len {
                        let chosen = self.view.values[idx].clone();
                        self.view.finish(&mut stderr, Some(&chosen))?;
                        return Ok(Ok(chosen));
                    }
                }
                0x1b => match reader.read_escape() {
                    None => {
                        self.view.finish(&mut stderr, None)?;
                        return Ok(Err("prompt canceled".into()));
                    }
                    Some(-1) => {
                        selected = (selected + len - 1) % len;
                        self.view.draw(&mut stderr, selected, true)?;
                    }
                    Some(1) => {
                        selected = (selected + 1) % len;
                        self.view.draw(&mut stderr, selected, true)?;
                    }
                    Some(_) => {}
                },
                _ => {}
            }
        }
    }
}
