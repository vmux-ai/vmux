use super::state::PointerInput;
#[cfg(target_os = "macos")]
use super::state::PointerState;
use bevy::prelude::*;
use bevy_cef::core::prelude::NativeMouseButtons;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

#[derive(Resource, Clone, Default)]
pub struct PointerInbox(pub(super) Arc<Mutex<PointerMailbox>>);

#[derive(Default)]
pub(super) struct PointerMailbox {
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

#[cfg(target_os = "macos")]
impl PointerOrigin {
    pub(super) fn from_pointer(
        window: Entity,
        native_window: isize,
        pointer: &PointerState,
    ) -> Self {
        Self {
            window,
            native_window,
            held: pointer.buttons.left || pointer.buttons.right || pointer.buttons.middle,
            position: pointer.position_px,
        }
    }
}

pub(super) const POINTER_INBOX_CAPACITY: usize = 256;

pub trait PointerInboxPort {
    fn set_native_enabled(&self, enabled: bool);

    fn cancel(&self);

    fn send(&self, input: PointerInput);

    fn source(&self, native_window: isize) -> Option<Entity>;

    fn position(&self, window: Entity) -> Option<Vec2>;

    fn release_outside(&self, buttons: NativeMouseButtons);
}

impl PointerInboxPort for PointerInbox {
    fn set_native_enabled(&self, enabled: bool) {
        let mut mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox.native_enabled = enabled;
        if !enabled {
            mailbox.origins.clear();
            mailbox.pending.clear();
            mailbox.reset = true;
        }
    }

    fn cancel(&self) {
        let mut mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox.pending.clear();
        mailbox.reset = true;
    }

    fn send(&self, input: PointerInput) {
        let mut mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if mailbox.pending.len() == POINTER_INBOX_CAPACITY {
            if let Some(index) = mailbox.pending.iter().position(|sample| sample.motion) {
                mailbox.pending.remove(index);
            } else {
                mailbox.pending.clear();
                mailbox.reset = true;
            }
        }
        mailbox.pending.push_back(input);
    }

    fn source(&self, native_window: isize) -> Option<Entity> {
        let mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox
            .origins
            .iter()
            .find(|origin| origin.native_window == native_window)
            .map(|origin| origin.window)
    }

    fn position(&self, window: Entity) -> Option<Vec2> {
        let mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        for input in mailbox.pending.iter().rev() {
            if input.window == window && input.position_px.is_some() {
                return input.position_px;
            }
        }
        mailbox
            .origins
            .iter()
            .find(|origin| origin.window == window)
            .and_then(|origin| origin.position)
    }

    fn release_outside(&self, buttons: NativeMouseButtons) {
        let mut mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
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
                .push_back(PointerInput::buttons(origin.window, buttons));
        }
    }
}

pub(super) trait PointerInboxQuery {
    fn uses_native(&self, window: Entity) -> bool;
}

impl PointerInboxQuery for PointerInbox {
    fn uses_native(&self, window: Entity) -> bool {
        let mailbox = self.0.lock().unwrap_or_else(|error| error.into_inner());
        mailbox.native_enabled && mailbox.origins.iter().any(|origin| origin.window == window)
    }
}
