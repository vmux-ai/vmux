use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::task::Waker;

use vmux_ecs::channel::AsyncChannel;

use crate::input::TuiTerminalInput;
use crate::terminal::{TerminalError, TerminalOptions};

#[cfg(not(unix))]
pub(crate) use other::{Host, TerminalRestore};
#[cfg(unix)]
pub(crate) use unix::{Host, TerminalRestore};

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

pub(crate) type OpenedTerminal = (
    AsyncChannel<TuiTerminalInput>,
    Arc<AtomicBool>,
    (u16, u16),
    Arc<TerminalRestore>,
);

pub(crate) trait TuiDomPlatform {
    fn open_terminal(
        options: TerminalOptions,
        wake: Waker,
    ) -> Result<OpenedTerminal, TerminalError>;

    fn restore_terminal(restore: &TerminalRestore);

    fn probe_kitty_keyboard() -> bool {
        false
    }
}
