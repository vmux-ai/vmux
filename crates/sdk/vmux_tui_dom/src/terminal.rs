use std::io::{self, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;

use vmux_ecs::channel::AsyncChannel;

pub use crate::parser::InputParser;

use crate::input::TuiTerminalInput;
use crate::platform::{Host, TerminalRestore, TuiDomPlatform};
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

pub struct TerminalDriver {
    options: TerminalOptions,
    inputs: AsyncChannel<TuiTerminalInput>,
    stop: Arc<AtomicBool>,
    initial_size: (u16, u16),
    restore: Arc<TerminalRestore>,
}

impl TerminalDriver {
    pub fn open(options: TerminalOptions, wake: Waker) -> Result<Self, TerminalError> {
        let (inputs, stop, initial_size, restore) = Host::open_terminal(options, wake)?;
        Ok(Self {
            options,
            inputs,
            stop,
            initial_size,
            restore,
        })
    }

    pub fn size(&self) -> (u16, u16) {
        self.initial_size
    }

    pub fn color_profile(&self) -> ColorProfile {
        self.options.color_profile
    }

    pub fn drain_inputs(&self) -> Vec<TuiTerminalInput> {
        self.inputs.drain()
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
        Host::restore_terminal(&self.restore);
    }
}
