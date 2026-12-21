use std::io::{self, Write};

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
    pub(crate) pending_input: Vec<u8>,
}

impl TerminalDriver {
    pub(crate) fn enter(mouse_motion: bool) -> io::Result<Self> {
        Ok(Self {
            _guard: RawGuard::enter(mouse_motion)?,
            pending_input: Vec::new(),
        })
    }
}
