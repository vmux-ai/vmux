use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::task::Waker;

use vmux_ecs::channel::{AsyncChannel, AsyncChannelOps, ChannelSender};

pub use crate::parser::InputParser;

use crate::input::TuiTerminalInput;
use crate::style::ColorProfile;

#[derive(Debug)]
pub enum TerminalError {
    NotATty,
    Io(io::Error),
}

impl std::fmt::Display for TerminalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotATty => write!(f, "vmux tui requires an interactive terminal (TTY)"),
            Self::Io(error) => write!(f, "terminal IO error: {error}"),
        }
    }
}

impl std::error::Error for TerminalError {}

impl From<io::Error> for TerminalError {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TerminalOptions {
    pub mouse_enabled: bool,
    pub kitty_keyboard: bool,
    pub color_profile: ColorProfile,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            mouse_enabled: true,
            kitty_keyboard: true,
            color_profile: ColorProfile::detect(),
        }
    }
}

#[cfg(unix)]
#[derive(Clone, Copy)]
struct SavedTerminalState {
    termios: libc::termios,
    mouse_enabled: bool,
    kitty_keyboard: bool,
}

#[cfg(unix)]
static SAVED_STATE: Mutex<Option<SavedTerminalState>> = Mutex::new(None);
#[cfg(unix)]
static PANIC_HOOK_INSTALLED: Once = Once::new();

#[cfg(unix)]
struct TerminalIo;

#[cfg(unix)]
impl TerminalIo {
    fn restore_saved_terminal() {
        let saved = SAVED_STATE.lock().ok().and_then(|mut slot| slot.take());
        let Some(saved) = saved else {
            return;
        };
        let mut seq = String::new();
        if saved.kitty_keyboard {
            seq.push_str("\x1b[<u");
        }
        if saved.mouse_enabled {
            seq.push_str("\x1b[?1006l\x1b[?1002l\x1b[?1000l");
        }
        seq.push_str("\x1b[?2004l\x1b[?1004l\x1b[?25h\x1b[0m\x1b[?1049l");
        let mut stdout = io::stdout();
        let _ = stdout.write_all(seq.as_bytes());
        let _ = stdout.flush();
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &saved.termios);
        }
    }

    fn query_terminal_size() -> Option<(u16, u16)> {
        let mut winsize = std::mem::MaybeUninit::<libc::winsize>::zeroed();
        let ok =
            unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, winsize.as_mut_ptr()) };
        if ok != 0 {
            return None;
        }
        let winsize = unsafe { winsize.assume_init() };
        (winsize.ws_col > 0 && winsize.ws_row > 0).then_some((winsize.ws_col, winsize.ws_row))
    }

    fn read_stdin_loop(
        tx: ChannelSender<TuiTerminalInput>,
        stop: Arc<AtomicBool>,
        mut last_size: (u16, u16),
    ) {
        let mut stdin = io::stdin();
        let mut buffer = [0u8; 4096];
        let mut parser = InputParser::default();
        while !stop.load(Ordering::Acquire) {
            if let Some(current) = Self::query_terminal_size()
                && current != last_size
            {
                last_size = current;
                let _ = tx.send(TuiTerminalInput::Resize {
                    cols: current.0,
                    rows: current.1,
                });
            }
            let mut pfd = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 100) };
            let errno = (ready < 0)
                .then(|| io::Error::last_os_error().raw_os_error())
                .flatten();
            match StdinPollOutcome::classify(ready, pfd.revents, errno) {
                StdinPollOutcome::Timeout => {
                    for event in parser.flush_pending() {
                        let _ = tx.send(event);
                    }
                    continue;
                }
                StdinPollOutcome::Interrupted => continue,
                StdinPollOutcome::Eof | StdinPollOutcome::Error => {
                    for event in parser.flush_pending() {
                        let _ = tx.send(event);
                    }
                    let _ = tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
                StdinPollOutcome::Readable => {}
            }
            match stdin.read(&mut buffer) {
                Ok(0) => {
                    for event in parser.flush_pending() {
                        let _ = tx.send(event);
                    }
                    let _ = tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
                Ok(read) => {
                    let events = parser.feed(&buffer[..read]);
                    for event in events {
                        let _ = tx.send(event);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
            }
        }
    }
}

pub struct TerminalDriver {
    options: TerminalOptions,
    inputs: AsyncChannel<TuiTerminalInput>,
    stop: Arc<AtomicBool>,
    initial_size: (u16, u16),
}

impl TerminalDriver {
    pub fn open(options: TerminalOptions, wake: Waker) -> Result<Self, TerminalError> {
        #[cfg(not(unix))]
        {
            let _ = (options, wake);
            Err(TerminalError::NotATty)
        }
        #[cfg(unix)]
        {
            let stdin_tty = unsafe { libc::isatty(libc::STDIN_FILENO) } == 1;
            let stdout_tty = unsafe { libc::isatty(libc::STDOUT_FILENO) } == 1;
            if !stdin_tty || !stdout_tty {
                return Err(TerminalError::NotATty);
            }
            let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
            if unsafe { libc::tcgetattr(libc::STDIN_FILENO, original.as_mut_ptr()) } != 0 {
                return Err(TerminalError::Io(io::Error::last_os_error()));
            }
            let original = unsafe { original.assume_init() };
            let mut raw = original;
            unsafe {
                libc::cfmakeraw(&mut raw);
            }
            raw.c_cc[libc::VMIN] = 0;
            raw.c_cc[libc::VTIME] = 1;
            if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &raw) } != 0 {
                return Err(TerminalError::Io(io::Error::last_os_error()));
            }
            if let Ok(mut slot) = SAVED_STATE.lock() {
                *slot = Some(SavedTerminalState {
                    termios: original,
                    mouse_enabled: options.mouse_enabled,
                    kitty_keyboard: options.kitty_keyboard,
                });
            }
            PANIC_HOOK_INSTALLED.call_once(|| {
                let previous = std::panic::take_hook();
                std::panic::set_hook(Box::new(move |info| {
                    TerminalIo::restore_saved_terminal();
                    previous(info);
                }));
            });
            let mut enter = String::from("\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[?1004h");
            if options.mouse_enabled {
                enter.push_str("\x1b[?1000h\x1b[?1002h\x1b[?1006h");
            }
            if options.kitty_keyboard {
                enter.push_str("\x1b[>1u");
            }
            let mut stdout = io::stdout();
            if let Err(error) = stdout
                .write_all(enter.as_bytes())
                .and_then(|()| stdout.flush())
            {
                TerminalIo::restore_saved_terminal();
                return Err(TerminalError::Io(error));
            }

            let size = TerminalIo::query_terminal_size().unwrap_or((80, 24));
            let (tx, rx) = AsyncChannelOps::unbounded_with_waker(wake);
            let stop = Arc::new(AtomicBool::new(false));
            let stop_reader = Arc::clone(&stop);
            bevy_tasks::IoTaskPool::get_or_init(bevy_tasks::TaskPool::new)
                .spawn(async move { TerminalIo::read_stdin_loop(tx, stop_reader, size) })
                .detach();

            Ok(Self {
                options,
                inputs: rx,
                stop,
                initial_size: size,
            })
        }
    }

    pub fn size(&self) -> (u16, u16) {
        self.initial_size
    }

    pub fn color_profile(&self) -> ColorProfile {
        self.options.color_profile
    }

    pub fn drain_inputs(&self) -> Vec<TuiTerminalInput> {
        AsyncChannelOps(&self.inputs).drain()
    }

    pub fn write_frame(&self, bytes: &[u8]) -> io::Result<()> {
        if !bytes.is_empty() {
            let mut stdout = io::stdout().lock();
            stdout.write_all(bytes)?;
            stdout.flush()?;
        }
        Ok(())
    }
}

impl Drop for TerminalDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        TerminalIo::restore_saved_terminal();
    }
}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StdinPollOutcome {
    Timeout,
    Readable,
    Eof,
    Interrupted,
    Error,
}

#[cfg(unix)]
impl StdinPollOutcome {
    fn classify(ready: libc::c_int, revents: libc::c_short, errno: Option<i32>) -> Self {
        if ready == 0 {
            return Self::Timeout;
        }
        if ready < 0 {
            if errno == Some(libc::EINTR) {
                return Self::Interrupted;
            }
            return Self::Error;
        }
        if (revents & libc::POLLIN) != 0 {
            return Self::Readable;
        }
        if (revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0 {
            return Self::Eof;
        }
        Self::Timeout
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn classify_poll_result_distinguishes_timeout_readable_eof_and_errors() {
        assert_eq!(
            StdinPollOutcome::classify(0, 0, None),
            StdinPollOutcome::Timeout
        );
        assert_eq!(
            StdinPollOutcome::classify(1, libc::POLLIN, None),
            StdinPollOutcome::Readable
        );
        assert_eq!(
            StdinPollOutcome::classify(1, libc::POLLIN | libc::POLLHUP, None),
            StdinPollOutcome::Readable
        );
        assert_eq!(
            StdinPollOutcome::classify(1, libc::POLLHUP, None),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::classify(1, libc::POLLERR, None),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::classify(1, libc::POLLNVAL, None),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::classify(-1, 0, Some(libc::EINTR)),
            StdinPollOutcome::Interrupted
        );
        assert_eq!(
            StdinPollOutcome::classify(-1, 0, Some(libc::EBADF)),
            StdinPollOutcome::Error
        );
    }
}
