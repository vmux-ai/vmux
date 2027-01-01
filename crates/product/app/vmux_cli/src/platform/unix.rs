use std::fs::OpenOptions;
use std::io::{self, StderrLock, Write};
use std::mem::MaybeUninit;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

use vmux_tui::{Rgb, Theme, ThemePreset, ThemeStore};

use super::{InteractiveSelection, NonblockingReadFlags};

impl From<(&str, &[String])> for InteractiveSelection {
    fn from((label, values): (&str, &[String])) -> Self {
        Self(Result::<String, String>::try_from(RawSelector(label, values)).ok())
    }
}

impl From<&mut OpenOptions> for NonblockingReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NONBLOCK);
        Self(())
    }
}

struct RawModeGuard {
    fd: libc::c_int,
    original: libc::termios,
}

impl TryFrom<libc::c_int> for RawModeGuard {
    type Error = io::Error;

    fn try_from(fd: libc::c_int) -> io::Result<Self> {
        let mut original = MaybeUninit::<libc::termios>::uninit();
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

impl<'a> From<(&'a str, &'a [String])> for SelectorView<'a> {
    fn from((label, values): (&'a str, &'a [String])) -> Self {
        let preset = ThemePreset::from(ThemeStore::default());
        let palette = Theme::from((preset, false)).palette;
        let ansi = |c: Rgb| format!("\x1b[38;2;{};{};{}m", c.0, c.1, c.2);
        Self {
            label,
            values,
            accent: ansi(palette.accent),
            primary: ansi(palette.primary),
            muted: ansi(palette.muted),
        }
    }
}

struct SelectorDraw<'a, 'b>(
    &'a SelectorView<'a>,
    &'b mut StderrLock<'static>,
    usize,
    bool,
);

impl TryFrom<SelectorDraw<'_, '_>> for () {
    type Error = io::Error;

    fn try_from(SelectorDraw(view, out, selected, rewind): SelectorDraw<'_, '_>) -> io::Result<()> {
        if rewind {
            write!(out, "\x1b[{}A", view.values.len())?;
        }
        for (idx, item) in view.values.iter().enumerate() {
            if idx == selected {
                writeln!(out, "\x1b[2K  {}❯ {item}\x1b[0m", view.primary)?;
            } else {
                writeln!(out, "\x1b[2K    {}{item}\x1b[0m", view.muted)?;
            }
        }
        out.flush()
    }
}

struct SelectorFinish<'a, 'b>(
    &'a SelectorView<'a>,
    &'b mut StderrLock<'static>,
    Option<&'a str>,
);

impl TryFrom<SelectorFinish<'_, '_>> for () {
    type Error = io::Error;

    fn try_from(SelectorFinish(view, out, chosen): SelectorFinish<'_, '_>) -> io::Result<()> {
        write!(out, "\x1b[{}A", view.values.len())?;
        for _ in view.values {
            writeln!(out, "\x1b[2K")?;
        }
        write!(out, "\x1b[{}A", view.values.len())?;
        if let Some(chosen) = chosen {
            writeln!(
                out,
                "\x1b[1A\x1b[2K{}✓\x1b[0m {}: {}{chosen}\x1b[0m",
                view.primary, view.label, view.primary
            )?;
        }
        out.flush()
    }
}

#[derive(Clone, Copy)]
struct RawByteRead(libc::c_int);

impl TryFrom<RawByteRead> for Option<u8> {
    type Error = io::Error;

    fn try_from(fd: RawByteRead) -> io::Result<Self> {
        let mut byte = 0u8;
        loop {
            let rc = unsafe { libc::read(fd.0, (&raw mut byte).cast::<libc::c_void>(), 1) };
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
}

#[derive(Clone, Copy)]
struct FdPollReady(libc::c_int, libc::c_int);

impl From<FdPollReady> for bool {
    fn from(FdPollReady(fd, timeout_ms): FdPollReady) -> Self {
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        rc > 0 && (pfd.revents & (libc::POLLIN | libc::POLLHUP)) != 0
    }
}

#[derive(Clone, Copy)]
struct EscapeReader(libc::c_int);

impl From<EscapeReader> for Option<i8> {
    fn from(reader: EscapeReader) -> Self {
        if !bool::from(FdPollReady(reader.0, 35)) {
            return None;
        }
        let prefix = Option::<u8>::try_from(RawByteRead(reader.0)).ok()??;
        if !matches!(prefix, b'[' | b'O') {
            return Some(0);
        }
        let mut seq = Vec::with_capacity(8);
        for _ in 0..16 {
            if !bool::from(FdPollReady(reader.0, 15)) {
                break;
            }
            let Some(byte) = Option::<u8>::try_from(RawByteRead(reader.0)).ok()? else {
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

struct RawSelector<'a>(&'a str, &'a [String]);

impl TryFrom<RawSelector<'_>> for Result<String, String> {
    type Error = io::Error;

    fn try_from(RawSelector(label, values): RawSelector<'_>) -> io::Result<Self> {
        let view = SelectorView::from((label, values));
        let stdin = io::stdin();
        let fd = stdin.as_raw_fd();
        let mut stderr = io::stderr().lock();
        let _guard = RawModeGuard::try_from(fd)?;
        let len = view.values.len();
        let mut selected = 0usize;
        writeln!(
            stderr,
            "{}?\x1b[0m {} {}(↑/↓ to move, Enter to select, Esc to cancel)\x1b[0m",
            view.accent, view.label, view.muted
        )?;
        <()>::try_from(SelectorDraw(&view, &mut stderr, selected, false))?;
        loop {
            let Some(byte) = Option::<u8>::try_from(RawByteRead(fd))? else {
                return Ok(Err("prompt canceled".into()));
            };
            let delta = match byte {
                b'\r' | b'\n' => {
                    let chosen = view.values[selected].clone();
                    <()>::try_from(SelectorFinish(&view, &mut stderr, Some(&chosen)))?;
                    return Ok(Ok(chosen));
                }
                3 | 4 | b'q' => {
                    <()>::try_from(SelectorFinish(&view, &mut stderr, None))?;
                    return Ok(Err("prompt canceled".into()));
                }
                b'k' => -1,
                b'j' => 1,
                b'1'..=b'9' => {
                    let idx = usize::from(byte - b'1');
                    if idx < len {
                        let chosen = view.values[idx].clone();
                        <()>::try_from(SelectorFinish(&view, &mut stderr, Some(&chosen)))?;
                        return Ok(Ok(chosen));
                    }
                    0
                }
                0x1b => match Option::<i8>::from(EscapeReader(fd)) {
                    None => {
                        <()>::try_from(SelectorFinish(&view, &mut stderr, None))?;
                        return Ok(Err("prompt canceled".into()));
                    }
                    Some(step) => step,
                },
                _ => 0,
            };
            if delta != 0 {
                selected = if delta < 0 {
                    (selected + len - 1) % len
                } else {
                    (selected + 1) % len
                };
                <()>::try_from(SelectorDraw(&view, &mut stderr, selected, true))?;
            }
        }
    }
}
