use std::task::Waker;

use super::{OpenedTerminal, TuiDomPlatform};
use crate::terminal::{TerminalError, TerminalOptions};

pub(crate) struct TerminalRestore;

pub(crate) struct Host;

impl TuiDomPlatform for Host {
    fn open_terminal(
        _options: TerminalOptions,
        _wake: Waker,
    ) -> Result<OpenedTerminal, TerminalError> {
        Err(TerminalError::NotATty)
    }

    fn restore_terminal(_restore: &TerminalRestore) {}
}
