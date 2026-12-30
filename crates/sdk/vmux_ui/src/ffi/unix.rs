use std::io::{self, Read, Write};
use std::mem::MaybeUninit;
use std::panic;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;

use bevy_tasks::{IoTaskPool, TaskPool};
use vmux_ecs::channel::ChannelSender;

use super::{OpenedTerminal, TerminalRestored};
use crate::tui::input::TuiTerminalInput;
use crate::tui::parser::InputParser;
use crate::tui::terminal::{TerminalError, TerminalOptions};

pub(crate) struct TerminalRestore {
    termios: libc::termios,
    mouse_enabled: bool,
    kitty_pushed: bool,
    restored: AtomicBool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KittyProbeResponse(Option<bool>);

impl From<&[u8]> for KittyProbeResponse {
    fn from(bytes: &[u8]) -> Self {
        let mut idx = 0;
        let mut saw_da1 = false;
        while idx + 2 < bytes.len() {
            if bytes[idx] == 0x1b && bytes[idx + 1] == b'[' && bytes[idx + 2] == b'?' {
                let rest = &bytes[idx + 3..];
                if let Some(end) = rest.iter().position(|&b| (0x40..=0x7e).contains(&b)) {
                    let final_byte = rest[end];
                    if final_byte == b'u' {
                        return Self(Some(true));
                    }
                    if final_byte == b'c' {
                        saw_da1 = true;
                    }
                    idx += 3 + end + 1;
                    continue;
                }
            }
            idx += 1;
        }
        Self(saw_da1.then_some(false))
    }
}

struct KittyKeyboardProbed(bool);

impl From<()> for KittyKeyboardProbed {
    fn from((): ()) -> Self {
        let mut stdout = io::stdout();
        if stdout
            .write_all(b"\x1b[?u\x1b[c")
            .and_then(|()| stdout.flush())
            .is_err()
        {
            return Self(false);
        }
        let mut stdin = io::stdin();
        let mut collected = Vec::with_capacity(64);
        let mut chunk = [0u8; 64];
        for _ in 0..4 {
            let mut pfd = libc::pollfd {
                fd: libc::STDIN_FILENO,
                events: libc::POLLIN,
                revents: 0,
            };
            let ready = unsafe { libc::poll(&mut pfd, 1, 15) };
            if ready <= 0 || (pfd.revents & libc::POLLIN) == 0 {
                break;
            }
            match stdin.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    collected.extend_from_slice(&chunk[..n]);
                    if let KittyProbeResponse(Some(supported)) =
                        KittyProbeResponse::from(collected.as_slice())
                    {
                        return Self(supported);
                    }
                }
            }
        }
        Self(matches!(
            KittyProbeResponse::from(collected.as_slice()),
            KittyProbeResponse(Some(true))
        ))
    }
}

impl TryFrom<(TerminalOptions, Waker)> for OpenedTerminal {
    type Error = TerminalError;

    fn try_from((options, wake): (TerminalOptions, Waker)) -> Result<Self, Self::Error> {
        let stdin_tty = unsafe { libc::isatty(libc::STDIN_FILENO) } == 1;
        let stdout_tty = unsafe { libc::isatty(libc::STDOUT_FILENO) } == 1;
        if !stdin_tty || !stdout_tty {
            return Err(TerminalError::NotATty);
        }
        let mut original = MaybeUninit::<libc::termios>::uninit();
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
        let kitty_pushed = options.kitty_keyboard && KittyKeyboardProbed::from(()).0;
        let restore = Arc::new(TerminalRestore {
            termios: original,
            mouse_enabled: options.mouse_enabled,
            kitty_pushed,
            restored: AtomicBool::new(false),
        });
        let previous = panic::take_hook();
        let panic_restore = Arc::clone(&restore);
        panic::set_hook(Box::new(move |info| {
            let _ = TerminalRestored::from(panic_restore.as_ref());
            previous(info);
        }));
        let mut enter = String::from("\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[?1004h");
        if options.mouse_enabled {
            enter.push_str("\x1b[?1000h\x1b[?1002h\x1b[?1006h");
        }
        if kitty_pushed {
            enter.push_str("\x1b[>1u");
        }
        let mut stdout = io::stdout();
        if let Err(error) = stdout
            .write_all(enter.as_bytes())
            .and_then(|()| stdout.flush())
        {
            let _ = TerminalRestored::from(restore.as_ref());
            return Err(TerminalError::Io(error));
        }

        let mut winsize = MaybeUninit::<libc::winsize>::zeroed();
        let size =
            if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, winsize.as_mut_ptr()) }
                == 0
            {
                let winsize = unsafe { winsize.assume_init() };
                if winsize.ws_col > 0 && winsize.ws_row > 0 {
                    (winsize.ws_col, winsize.ws_row)
                } else {
                    (80, 24)
                }
            } else {
                (80, 24)
            };
        let (tx, rx) = ChannelSender::unbounded_with_waker(wake);
        let stop = Arc::new(AtomicBool::new(false));
        let reader = StdinReader {
            tx,
            stop: Arc::clone(&stop),
            last_size: size,
        };
        IoTaskPool::get_or_init(TaskPool::new)
            .spawn(async move {
                let () = reader.into();
            })
            .detach();

        Ok(Self(rx, stop, size, restore))
    }
}

impl From<&TerminalRestore> for TerminalRestored {
    fn from(restore: &TerminalRestore) -> Self {
        if restore.restored.swap(true, Ordering::AcqRel) {
            return Self;
        }
        let mut seq = String::new();
        if restore.kitty_pushed {
            seq.push_str("\x1b[<u");
        }
        if restore.mouse_enabled {
            seq.push_str("\x1b[?1006l\x1b[?1002l\x1b[?1000l");
        }
        seq.push_str("\x1b[?2004l\x1b[?1004l\x1b[?25h\x1b[0m\x1b[?1049l");
        let mut stdout = io::stdout();
        let _ = stdout.write_all(seq.as_bytes());
        let _ = stdout.flush();
        unsafe {
            libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &restore.termios);
        }
        Self
    }
}

struct StdinReader {
    tx: ChannelSender<TuiTerminalInput>,
    stop: Arc<AtomicBool>,
    last_size: (u16, u16),
}

impl From<StdinReader> for () {
    fn from(mut reader: StdinReader) {
        let mut stdin = io::stdin();
        let mut buffer = [0u8; 4096];
        let mut parser = InputParser::default();
        while !reader.stop.load(Ordering::Acquire) {
            let mut winsize = MaybeUninit::<libc::winsize>::zeroed();
            if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, winsize.as_mut_ptr()) }
                == 0
            {
                let winsize = unsafe { winsize.assume_init() };
                if winsize.ws_col > 0 && winsize.ws_row > 0 {
                    let current = (winsize.ws_col, winsize.ws_row);
                    if current != reader.last_size {
                        reader.last_size = current;
                        let _ = reader.tx.send(TuiTerminalInput::Resize {
                            cols: current.0,
                            rows: current.1,
                        });
                    }
                }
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
            match StdinPollOutcome::from((ready, pfd.revents, errno)) {
                StdinPollOutcome::Timeout => {
                    let _ = parser.flush();
                    for event in &mut parser {
                        let _ = reader.tx.send(event);
                    }
                    continue;
                }
                StdinPollOutcome::Interrupted => continue,
                StdinPollOutcome::Eof | StdinPollOutcome::Error => {
                    let _ = parser.flush();
                    for event in &mut parser {
                        let _ = reader.tx.send(event);
                    }
                    let _ = reader.tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
                StdinPollOutcome::Readable => {}
            }
            match stdin.read(&mut buffer) {
                Ok(0) => {
                    let _ = parser.flush();
                    for event in &mut parser {
                        let _ = reader.tx.send(event);
                    }
                    let _ = reader.tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
                Ok(read) => {
                    let _ = parser.write_all(&buffer[..read]);
                    for event in &mut parser {
                        let _ = reader.tx.send(event);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    let _ = reader.tx.send(TuiTerminalInput::Interrupt);
                    break;
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StdinPollOutcome {
    Timeout,
    Readable,
    Eof,
    Interrupted,
    Error,
}

impl From<(libc::c_int, libc::c_short, Option<i32>)> for StdinPollOutcome {
    fn from((ready, revents, errno): (libc::c_int, libc::c_short, Option<i32>)) -> Self {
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

#[cfg(test)]
mod tests {
    use super::{KittyProbeResponse, StdinPollOutcome};

    #[test]
    fn kitty_probe_parses_supported_da1_only_and_empty_responses() {
        assert_eq!(
            KittyProbeResponse::from(b"\x1b[?0u\x1b[?62;c".as_slice()),
            KittyProbeResponse(Some(true))
        );
        assert_eq!(
            KittyProbeResponse::from(b"\x1b[?1;2c".as_slice()),
            KittyProbeResponse(Some(false))
        );
        assert_eq!(
            KittyProbeResponse::from(b"".as_slice()),
            KittyProbeResponse(None)
        );
    }

    #[test]
    fn classify_poll_result_distinguishes_timeout_readable_eof_and_errors() {
        assert_eq!(
            StdinPollOutcome::from((0, 0, None)),
            StdinPollOutcome::Timeout
        );
        assert_eq!(
            StdinPollOutcome::from((1, libc::POLLIN, None)),
            StdinPollOutcome::Readable
        );
        assert_eq!(
            StdinPollOutcome::from((1, libc::POLLIN | libc::POLLHUP, None)),
            StdinPollOutcome::Readable
        );
        assert_eq!(
            StdinPollOutcome::from((1, libc::POLLHUP, None)),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::from((1, libc::POLLERR, None)),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::from((1, libc::POLLNVAL, None)),
            StdinPollOutcome::Eof
        );
        assert_eq!(
            StdinPollOutcome::from((-1, 0, Some(libc::EINTR))),
            StdinPollOutcome::Interrupted
        );
        assert_eq!(
            StdinPollOutcome::from((-1, 0, Some(libc::EBADF))),
            StdinPollOutcome::Error
        );
    }
}
