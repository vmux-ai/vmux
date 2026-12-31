use super::state::{PointerButtons, PointerInput, PointerState};
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Component, Clone, Default)]
pub struct PointerInbox(pub PointerMailbox);

#[derive(Clone, Default)]
pub struct PointerMailbox(pub(super) Arc<Mutex<PointerMailboxState>>);

#[derive(Default)]
pub(super) struct PointerMailboxState {
    pub(super) pending: VecDeque<PointerInput>,
    pub(super) reset: bool,
    native_enabled: bool,
    pub(super) origins: Vec<PointerOrigin>,
}

#[derive(Clone, Copy)]
pub(super) struct PointerOrigin {
    window: Entity,
    native_window: isize,
    held: bool,
    position: Option<Vec2>,
}

impl From<(Entity, isize, &PointerState)> for PointerOrigin {
    fn from((window, native_window, pointer): (Entity, isize, &PointerState)) -> Self {
        Self {
            window,
            native_window,
            held: pointer.buttons.left || pointer.buttons.right || pointer.buttons.middle,
            position: pointer.position_px,
        }
    }
}

pub(super) const POINTER_INBOX_CAPACITY: usize = 256;

pub struct PointerMailboxUpdate;

impl From<(&PointerMailbox, bool)> for PointerMailboxUpdate {
    fn from((mailbox, enabled): (&PointerMailbox, bool)) -> Self {
        let mut mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox.native_enabled = enabled;
        if !enabled {
            mailbox.origins.clear();
            mailbox.pending.clear();
            mailbox.reset = true;
        }
        Self
    }
}

impl From<&PointerMailbox> for () {
    fn from(mailbox: &PointerMailbox) -> Self {
        let mut mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox.pending.clear();
        mailbox.reset = true;
    }
}

impl From<(&PointerMailbox, PointerInput)> for PointerMailboxUpdate {
    fn from((mailbox, input): (&PointerMailbox, PointerInput)) -> Self {
        let mut mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        if mailbox.pending.len() == POINTER_INBOX_CAPACITY {
            if let Some(index) = mailbox.pending.iter().position(|sample| sample.motion) {
                mailbox.pending.remove(index);
            } else {
                mailbox.pending.clear();
                mailbox.reset = true;
            }
        }
        mailbox.pending.push_back(input);
        Self
    }
}

pub struct PointerWindow(pub Option<Entity>);

impl From<(&PointerMailbox, isize)> for PointerWindow {
    fn from((mailbox, native_window): (&PointerMailbox, isize)) -> Self {
        let mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        Self(
            mailbox
                .origins
                .iter()
                .find(|origin| origin.native_window == native_window)
                .map(|origin| origin.window),
        )
    }
}

pub struct PointerPosition(pub Option<Vec2>);

impl From<(&PointerMailbox, Entity)> for PointerPosition {
    fn from((mailbox, window): (&PointerMailbox, Entity)) -> Self {
        let mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        for input in mailbox.pending.iter().rev() {
            if input.window == window && input.position_px.is_some() {
                return Self(input.position_px);
            }
        }
        Self(
            mailbox
                .origins
                .iter()
                .find(|origin| origin.window == window)
                .and_then(|origin| origin.position),
        )
    }
}

impl From<(&PointerMailbox, PointerButtons)> for PointerMailboxUpdate {
    fn from((mailbox, buttons): (&PointerMailbox, PointerButtons)) -> Self {
        let mut mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        let origins = mailbox.origins.clone();
        for origin in origins {
            let pending_held = mailbox
                .pending
                .iter()
                .rev()
                .find(|sample| sample.window == origin.window)
                .is_some_and(|sample| {
                    sample.buttons.left || sample.buttons.right || sample.buttons.middle
                });
            if !origin.held && !pending_held {
                continue;
            }
            if mailbox.pending.len() == POINTER_INBOX_CAPACITY {
                mailbox.pending.clear();
                mailbox.reset = true;
            }
            mailbox
                .pending
                .push_back(PointerInput::from((origin.window, buttons)));
        }
        Self
    }
}

pub struct PointerWindowTracked(pub bool);

impl From<(&PointerMailbox, Entity)> for PointerWindowTracked {
    fn from((mailbox, window): (&PointerMailbox, Entity)) -> Self {
        let mailbox = mailbox.0.lock().unwrap_or_else(|error| error.into_inner());
        Self(mailbox.native_enabled && mailbox.origins.iter().any(|origin| origin.window == window))
    }
}
