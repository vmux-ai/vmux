#[cfg(feature = "theme")]
use std::fs::OpenOptions;
#[cfg(feature = "dom")]
use std::sync::Arc;
#[cfg(feature = "dom")]
use std::sync::atomic::AtomicBool;
#[cfg(feature = "dom")]
use std::task::Waker;

#[cfg(feature = "dom")]
use vmux_ecs::channel::AsyncChannel;

#[cfg(feature = "dom")]
use crate::input::TuiTerminalInput;
#[cfg(feature = "dom")]
use crate::terminal::{TerminalError, TerminalOptions};

#[cfg(not(unix))]
pub(crate) use other::Host;
#[cfg(all(not(unix), feature = "dom"))]
pub(crate) use other::TerminalRestore;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(all(unix, feature = "dom"))]
pub(crate) use unix::TerminalRestore;

#[cfg(not(unix))]
mod other;
#[cfg(unix)]
mod unix;

#[cfg(feature = "dom")]
pub(crate) type OpenedTerminal = (
    AsyncChannel<TuiTerminalInput>,
    Arc<AtomicBool>,
    (u16, u16),
    Arc<TerminalRestore>,
);

pub(crate) trait TuiDomPlatform {
    #[cfg(feature = "theme")]
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "dom")]
    fn open_terminal(
        options: TerminalOptions,
        wake: Waker,
    ) -> Result<OpenedTerminal, TerminalError>;

    #[cfg(feature = "dom")]
    fn restore_terminal(restore: &TerminalRestore);
}
