use std::io::{self, Write};
use std::mem;

use bevy_ecs::prelude::Component;

use crate::platform::TerminationSignalsInstalled;
use crate::tty_session::{TerminalEnterSequence, TerminalExitSequence, TtyTerminalModes};

pub(crate) struct RawGuard {
    original: libc::termios,
    modes: TtyTerminalModes,
}

impl TryFrom<TtyTerminalModes> for RawGuard {
    type Error = io::Error;

    fn try_from(modes: TtyTerminalModes) -> io::Result<Self> {
        let mut original = unsafe { mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(libc::STDIN_FILENO, &mut original) } != 0 {
            return Err(io::Error::last_os_error());
        }
        if modes.install_signal_handlers {
            let _ = TerminationSignalsInstalled::from(());
        }
        let mut raw = original;
        raw.c_iflag &= !(libc::ICRNL | libc::IXON);
        raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
        raw.c_cc[libc::VMIN] = 0;
        raw.c_cc[libc::VTIME] = 0;
        if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let enter = TerminalEnterSequence::from(modes);
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(enter.0.as_bytes());
        let _ = stdout.flush();
        Ok(Self { original, modes })
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &self.original);
        }
        let exit = TerminalExitSequence::from(self.modes);
        let mut stdout = io::stdout().lock();
        let _ = stdout.write_all(exit.0.as_bytes());
        let _ = stdout.flush();
    }
}

#[derive(Component)]
pub(crate) struct TerminalDriver {
    _guard: RawGuard,
    pub(crate) pending_input: Vec<u8>,
}

impl TryFrom<TtyTerminalModes> for TerminalDriver {
    type Error = io::Error;

    fn try_from(modes: TtyTerminalModes) -> io::Result<Self> {
        Ok(Self {
            _guard: RawGuard::try_from(modes)?,
            pending_input: Vec::new(),
        })
    }
}
