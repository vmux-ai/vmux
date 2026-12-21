use std::time::Instant;

use bevy::prelude::*;
use vmux_command::KeyCombo;

#[derive(Component, Default, Clone, Copy, Debug)]
pub(crate) struct TerminalMode {
    pub(crate) mouse_capture: bool,
    pub(crate) copy_mode: bool,
    pub(crate) focus_reporting: bool,
}

#[derive(Component, Default)]
pub(crate) struct TerminalCopyMode {
    pub(crate) active: bool,
    pub(crate) input: CopyModeInputState,
}

pub(crate) struct CopyModeState<'a>(pub(crate) &'a mut TerminalCopyMode);

impl CopyModeState<'_> {
    pub(crate) fn set(&mut self, active: bool) {
        self.0.active = active;
        if !active {
            self.0.input = CopyModeInputState::default();
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct CopyModeInputState {
    pub(crate) pending_key: Option<CopyModePendingKey>,
    pub(crate) count: Option<u16>,
    pub(crate) prompt: Option<CopyModePrompt>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyModePromptKind {
    SearchForward,
    SearchBackward,
    GotoLine,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CopyModePrompt {
    pub(crate) kind: CopyModePromptKind,
    pub(crate) input: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CopyModePendingKey {
    G,
    FindForward,
    FindBackward,
    TillForward,
    TillBackward,
}

#[derive(Component, Default)]
pub(crate) struct TerminalShortcutState {
    pub(crate) pending_prefix: Option<(KeyCombo, Instant)>,
    pub(crate) repeating: bool,
}
