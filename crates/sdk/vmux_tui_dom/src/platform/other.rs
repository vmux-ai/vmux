#[cfg(feature = "theme")]
use std::fs::OpenOptions;
#[cfg(feature = "dom")]
use std::task::Waker;

#[cfg(feature = "dom")]
use super::OpenedTerminal;
use super::TuiDomPlatform;
#[cfg(feature = "dom")]
use crate::terminal::{TerminalError, TerminalOptions};

#[cfg(feature = "dom")]
pub(crate) struct TerminalRestore;

pub(crate) struct Host;

impl TuiDomPlatform for Host {
    #[cfg(feature = "theme")]
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    #[cfg(feature = "dom")]
    fn open_terminal(
        _options: TerminalOptions,
        _wake: Waker,
    ) -> Result<OpenedTerminal, TerminalError> {
        Err(TerminalError::NotATty)
    }

    #[cfg(feature = "dom")]
    fn restore_terminal(_restore: &TerminalRestore) {}
}
