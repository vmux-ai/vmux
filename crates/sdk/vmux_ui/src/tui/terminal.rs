use std::error::Error;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::Waker;

use vmux_ecs::channel::AsyncChannel;

pub use crate::tui::parser::InputParser;

use crate::ffi::{OpenedTerminal, TerminalRestore, TerminalRestored};
use crate::tui::input::TuiTerminalInput;
use crate::tui::style::{ColorProfile, KittyKeyboardSupport, TerminalEnv};

#[derive(Debug)]
pub enum TerminalError {
    NotATty,
    Io(io::Error),
}

impl fmt::Display for TerminalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotATty => write!(f, "vmux tui requires an interactive terminal (TTY)"),
            Self::Io(error) => write!(f, "terminal IO error: {error}"),
        }
    }
}

impl Error for TerminalError {}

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
    pub tmux: bool,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            mouse_enabled: true,
            kitty_keyboard: false,
            color_profile: ColorProfile::from(&TerminalEnv::default()),
            tmux: false,
        }
    }
}

impl From<&TerminalEnv> for TerminalOptions {
    fn from(env: &TerminalEnv) -> Self {
        let is_dumb = env
            .term
            .as_deref()
            .is_some_and(|value| value.trim().eq_ignore_ascii_case("dumb"));
        Self {
            mouse_enabled: !is_dumb,
            kitty_keyboard: KittyKeyboardSupport::from(env).0,
            color_profile: ColorProfile::from(env),
            tmux: env.tmux,
        }
    }
}

pub struct TerminalDriver {
    pub(crate) options: TerminalOptions,
    pub(crate) inputs: AsyncChannel<TuiTerminalInput>,
    stop: Arc<AtomicBool>,
    pub(crate) initial_size: (u16, u16),
    restore: Arc<TerminalRestore>,
}

impl TryFrom<(TerminalOptions, Waker)> for TerminalDriver {
    type Error = TerminalError;

    fn try_from((options, wake): (TerminalOptions, Waker)) -> Result<Self, Self::Error> {
        let OpenedTerminal(inputs, stop, initial_size, restore) =
            OpenedTerminal::try_from((options, wake))?;
        Ok(Self {
            options,
            inputs,
            stop,
            initial_size,
            restore,
        })
    }
}

impl Drop for TerminalDriver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TerminalRestored::from(self.restore.as_ref());
    }
}
