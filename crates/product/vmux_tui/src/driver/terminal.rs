use std::env;
use std::io::{self, IsTerminal, Write};

use bevy_ecs::prelude::Resource;

pub(crate) struct RawGuard {
    original: libc::termios,
    mouse_motion: bool,
}

impl RawGuard {
    fn enter(mouse_motion: bool) -> io::Result<Self> {
        let mut original = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut raw = original;
        raw.c_iflag &= !(libc::ICRNL | libc::IXON);
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let mut stdout = io::stdout().lock();
        let seq: &[u8] = if mouse_motion {
            b"\x1b[?1049h\x1b[?1000h\x1b[?1003h\x1b[?1006h\x1b[>1u\x1b[2J\x1b[H\x1b[?25l"
        } else {
            b"\x1b[?1049h\x1b[?1000h\x1b[?1002h\x1b[?1006h\x1b[>1u\x1b[2J\x1b[H\x1b[?25l"
        };
        let _ = stdout.write_all(seq);
        let _ = stdout.flush();
        Ok(Self {
            original,
            mouse_motion,
        })
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
        let mut stdout = io::stdout().lock();
        let seq: &[u8] = if self.mouse_motion {
            b"\x1b[<u\x1b[?1006l\x1b[?1003l\x1b[?1000l\x1b[?25h\x1b[?1049l\x1b[0m"
        } else {
            b"\x1b[<u\x1b[?1006l\x1b[?1002l\x1b[?1000l\x1b[?25h\x1b[?1049l\x1b[0m"
        };
        let _ = stdout.write_all(seq);
        let _ = stdout.flush();
    }
}

#[derive(Resource)]
pub(crate) struct TerminalDriver {
    _guard: RawGuard,
    pending_input: Vec<u8>,
}

impl TerminalDriver {
    pub(crate) fn enter(mouse_motion: bool) -> io::Result<Self> {
        Ok(Self {
            _guard: RawGuard::enter(mouse_motion)?,
            pending_input: Vec::new(),
        })
    }

    pub(crate) fn is_tty() -> bool {
        let ci = env::var_os("CI").is_some_and(|value| !value.is_empty());
        let dumb = env::var_os("TERM").is_some_and(|value| value == "dumb");
        let disabled = env::var_os("VMUX_NO_TUI")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && io::stderr().is_terminal()
            && !ci
            && !dumb
            && !disabled
    }

    pub(crate) fn supports_color() -> bool {
        io::stdout().is_terminal() && env::var_os("NO_COLOR").is_none()
    }

    #[cfg(feature = "runtime")]
    pub(crate) fn write_stdout(text: &str) {
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(text.as_bytes());
        let _ = stdout.flush();
    }

    pub(crate) fn size() -> (u16, u16) {
        let mut ws = unsafe { std::mem::zeroed::<libc::winsize>() };
        if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0
            && ws.ws_col > 0
            && ws.ws_row > 0
        {
            (ws.ws_col, ws.ws_row)
        } else {
            (120, 36)
        }
    }

    pub(crate) fn poll_chunk(&mut self, timeout_ms: i32) -> Option<(Vec<u8>, bool)> {
        let mut buffer = [0u8; 256];
        let count = Self::poll_stdin(&mut buffer, timeout_ms)?;
        if count == 0 {
            if self.pending_input.is_empty() {
                return Some((Vec::new(), false));
            }
            return Some((std::mem::take(&mut self.pending_input), true));
        }
        let mut combined = std::mem::take(&mut self.pending_input);
        let remaining = 4096usize.saturating_sub(combined.len());
        combined.extend_from_slice(&buffer[..count.min(remaining)]);
        Some((combined, false))
    }

    pub(crate) fn retain_tail(&mut self, tail: &[u8]) {
        self.pending_input.extend_from_slice(tail);
    }

    pub(crate) fn write_frame(&self, full_clear: bool, frame: &str) {
        let mut stdout = io::stdout().lock();
        if full_clear {
            let _ = stdout.write_all(b"\x1b[2J");
        }
        let _ = stdout.write_all(frame.as_bytes());
        let _ = stdout.flush();
    }

    pub(crate) fn incomplete_escape_tail(bytes: &[u8]) -> Option<usize> {
        if bytes.is_empty() || bytes[0] != 0x1b {
            return None;
        }
        if bytes.len() == 1 {
            return Some(1);
        }
        if bytes[1] == b'O' {
            if bytes.len() == 2 {
                return Some(2);
            }
            return None;
        }
        if bytes[1] == b'[' {
            if bytes.len() == 2 {
                return Some(2);
            }
            if bytes[2] == b'<' {
                let complete = bytes[3..].iter().any(|&b| b == b'M' || b == b'm');
                if !complete && bytes.len() < 32 {
                    return Some(bytes.len());
                }
                return None;
            }
            let complete = bytes[2..].iter().any(|&b| (0x40..=0x7e).contains(&b));
            if !complete && bytes.len() < 32 {
                return Some(bytes.len());
            }
        }
        None
    }

    fn poll_stdin(buffer: &mut [u8], timeout_ms: i32) -> Option<usize> {
        let mut pfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
        if ready <= 0 {
            return Some(0);
        }
        if (pfd.revents & libc::POLLIN) == 0 {
            if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
                return None;
            }
            return Some(0);
        }
        let n = unsafe {
            libc::read(
                libc::STDIN_FILENO,
                buffer.as_mut_ptr().cast::<libc::c_void>(),
                buffer.len(),
            )
        };
        if n > 0 {
            Some(n as usize)
        } else if n == 0 {
            None
        } else {
            match io::Error::last_os_error().kind() {
                io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock => Some(0),
                _ => None,
            }
        }
    }
}
