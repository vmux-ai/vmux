use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::task::Waker;
use std::thread;

pub use encoder::encode_frame_diff;
pub use parser::InputParser;

use crate::driver::grid::CellGrid;
use crate::input::TuiTerminalInput;
use crate::style::ColorProfile;

pub mod encoder;
pub mod parser;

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

pub struct TerminalDriver {
    options: TerminalOptions,
    inputs: mpsc::Receiver<TuiTerminalInput>,
    stop: Arc<AtomicBool>,
    last_size: (u16, u16),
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
                    restore_saved_terminal();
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
            stdout.write_all(enter.as_bytes())?;
            stdout.flush()?;

            let size = query_terminal_size().unwrap_or((80, 24));
            let (tx, rx) = mpsc::channel();
            let stop = Arc::new(AtomicBool::new(false));
            let stop_reader = Arc::clone(&stop);
            let _ = thread::Builder::new()
                .name("vmux-tui-stdin".to_string())
                .spawn(move || read_stdin_loop(tx, wake, stop_reader, size));

            Ok(Self {
                options,
                inputs: rx,
                stop,
                last_size: size,
            })
        }
    }

    pub fn size(&self) -> (u16, u16) {
        self.last_size
    }

    pub fn color_profile(&self) -> ColorProfile {
        self.options.color_profile
    }

    pub fn drain_inputs(&mut self) -> Vec<TuiTerminalInput> {
        let mut events = Vec::new();
        while let Ok(event) = self.inputs.try_recv() {
            if let TuiTerminalInput::Resize { cols, rows } = event {
                self.last_size = (cols, rows);
            }
            events.push(event);
        }
        events
    }

    pub fn flush_grid(&self, grid: &mut CellGrid) -> io::Result<()> {
        let bytes = encode_frame_diff(grid, self.options.color_profile);
        if !bytes.is_empty() {
            let mut stdout = io::stdout().lock();
            stdout.write_all(&bytes)?;
            stdout.flush()?;
        }
        grid.commit();
        Ok(())
    }
}

impl Drop for TerminalDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        #[cfg(unix)]
        restore_saved_terminal();
    }
}

#[cfg(unix)]
fn query_terminal_size() -> Option<(u16, u16)> {
    let mut winsize = std::mem::MaybeUninit::<libc::winsize>::zeroed();
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, winsize.as_mut_ptr()) };
    if ok != 0 {
        return None;
    }
    let winsize = unsafe { winsize.assume_init() };
    (winsize.ws_col > 0 && winsize.ws_row > 0).then_some((winsize.ws_col, winsize.ws_row))
}

#[cfg(unix)]
fn read_stdin_loop(
    tx: mpsc::Sender<TuiTerminalInput>,
    wake: Waker,
    stop: Arc<AtomicBool>,
    mut last_size: (u16, u16),
) {
    let mut stdin = io::stdin();
    let mut buffer = [0u8; 4096];
    let mut parser = InputParser::default();
    while !stop.load(Ordering::Acquire) {
        if let Some(current) = query_terminal_size()
            && current != last_size
        {
            last_size = current;
            let _ = tx.send(TuiTerminalInput::Resize {
                cols: current.0,
                rows: current.1,
            });
            wake.wake_by_ref();
        }
        match stdin.read(&mut buffer) {
            Ok(0) => continue,
            Ok(read) => {
                let events = parser.feed(&buffer[..read]);
                if !events.is_empty() {
                    for event in events {
                        let _ = tx.send(event);
                    }
                    wake.wake_by_ref();
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                let _ = tx.send(TuiTerminalInput::Interrupt);
                wake.wake_by_ref();
                break;
            }
        }
    }
}
