use std::task::Waker;

use super::{OpenedTerminal, TerminalRestored};
use crate::tui::terminal::{TerminalError, TerminalOptions};

pub(crate) struct TerminalRestore;

impl TryFrom<(TerminalOptions, Waker)> for OpenedTerminal {
    type Error = TerminalError;

    fn try_from((_options, _wake): (TerminalOptions, Waker)) -> Result<Self, Self::Error> {
        Err(TerminalError::NotATty)
    }
}

impl From<&TerminalRestore> for TerminalRestored {
    fn from(_restore: &TerminalRestore) -> Self {
        Self
    }
}
