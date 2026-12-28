use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use vmux_ecs::channel::AsyncChannel;

use crate::tui::input::TuiTerminalInput;

#[cfg(not(unix))]
pub(crate) use other::TerminalRestore;
#[cfg(unix)]
pub(crate) use unix::TerminalRestore;

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

pub(crate) struct OpenedTerminal(
    pub(crate) AsyncChannel<TuiTerminalInput>,
    pub(crate) Arc<AtomicBool>,
    pub(crate) (u16, u16),
    pub(crate) Arc<TerminalRestore>,
);

pub(crate) struct TerminalRestored;
