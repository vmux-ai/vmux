use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use tokio::sync::watch;
use vmux_ecs::channel::{AsyncChannel, ChannelSender};

use super::state::{PointerButtons, PointerInput, PointerState};

#[derive(Component, Clone, Default)]
pub struct PointerInbox(pub PointerMailbox);

#[derive(Clone)]
pub struct PointerMailbox {
    pub(super) sender: ChannelSender<PointerInput>,
    pub(super) receiver: Arc<AsyncChannel<PointerInput>>,
    pub(super) reset: Arc<AtomicBool>,
    native_enabled: Arc<AtomicBool>,
    pub(super) origins: watch::Sender<Vec<PointerOrigin>>,
    pub(super) latest: watch::Sender<Vec<PendingWindowState>>,
}

impl Default for PointerMailbox {
    fn default() -> Self {
        let (sender, receiver) = ChannelSender::bounded(POINTER_INBOX_CAPACITY);
        let (origins, _) = watch::channel(Vec::new());
        let (latest, _) = watch::channel(Vec::new());
        Self {
            sender,
            receiver: Arc::new(receiver),
            reset: Arc::new(AtomicBool::new(false)),
            native_enabled: Arc::new(AtomicBool::new(false)),
            origins,
            latest,
        }
    }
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

#[derive(Clone, Copy)]
pub(super) struct PendingWindowState {
    window: Entity,
    position: Option<Vec2>,
    held: bool,
}

#[derive(Clone, Copy)]
struct PendingWindowStateUpdated;

impl From<(&mut Vec<PendingWindowState>, PointerInput)> for PendingWindowStateUpdated {
    fn from((states, input): (&mut Vec<PendingWindowState>, PointerInput)) -> Self {
        let held = input.buttons.left || input.buttons.right || input.buttons.middle;
        if let Some(state) = states.iter_mut().find(|state| state.window == input.window) {
            if input.position_px.is_some() {
                state.position = input.position_px;
            }
            state.held = held;
        } else {
            states.push(PendingWindowState {
                window: input.window,
                position: input.position_px,
                held,
            });
        }
        Self
    }
}

pub(super) const POINTER_INBOX_CAPACITY: usize = 256;

pub struct PointerMailboxUpdate;

impl From<(&PointerMailbox, bool)> for PointerMailboxUpdate {
    fn from((mailbox, enabled): (&PointerMailbox, bool)) -> Self {
        mailbox.native_enabled.store(enabled, Ordering::Release);
        if !enabled {
            mailbox.origins.send_replace(Vec::new());
            let _ = mailbox.receiver.drain();
            mailbox.latest.send_replace(Vec::new());
            mailbox.reset.store(true, Ordering::Release);
        }
        Self
    }
}

impl From<&PointerMailbox> for () {
    fn from(mailbox: &PointerMailbox) -> Self {
        let _ = mailbox.receiver.drain();
        mailbox.latest.send_replace(Vec::new());
        mailbox.reset.store(true, Ordering::Release);
    }
}

impl From<(&PointerMailbox, PointerInput)> for PointerMailboxUpdate {
    fn from((mailbox, input): (&PointerMailbox, PointerInput)) -> Self {
        if let Err(error) = mailbox.sender.send(input) {
            let mut pending = mailbox.receiver.drain();
            let input = error.value;
            if pending.len() >= POINTER_INBOX_CAPACITY {
                if let Some(index) = pending.iter().position(|sample| sample.motion) {
                    pending.remove(index);
                    let mut rebuilt = Vec::<PendingWindowState>::new();
                    for sample in &pending {
                        let _ = PendingWindowStateUpdated::from((&mut rebuilt, *sample));
                    }
                    for sample in pending {
                        let _ = mailbox.sender.send(sample);
                    }
                    mailbox.latest.send_replace(rebuilt);
                } else {
                    mailbox.latest.send_replace(Vec::new());
                    mailbox.reset.store(true, Ordering::Release);
                }
            } else {
                for sample in pending {
                    let _ = mailbox.sender.send(sample);
                }
            }
            let _ = mailbox.sender.send(input);
        }
        mailbox.latest.send_modify(|states| {
            let _ = PendingWindowStateUpdated::from((states, input));
        });
        Self
    }
}

pub struct PointerWindow(pub Option<Entity>);

impl From<(&PointerMailbox, isize)> for PointerWindow {
    fn from((mailbox, native_window): (&PointerMailbox, isize)) -> Self {
        Self(
            mailbox
                .origins
                .borrow()
                .iter()
                .find(|origin| origin.native_window == native_window)
                .map(|origin| origin.window),
        )
    }
}

pub struct PointerPosition(pub Option<Vec2>);

impl From<(&PointerMailbox, Entity)> for PointerPosition {
    fn from((mailbox, window): (&PointerMailbox, Entity)) -> Self {
        if let Some(position) = mailbox
            .latest
            .borrow()
            .iter()
            .find(|state| state.window == window)
            .and_then(|state| state.position)
        {
            return Self(Some(position));
        }
        Self(
            mailbox
                .origins
                .borrow()
                .iter()
                .find(|origin| origin.window == window)
                .and_then(|origin| origin.position),
        )
    }
}

impl From<(&PointerMailbox, PointerButtons)> for PointerMailboxUpdate {
    fn from((mailbox, buttons): (&PointerMailbox, PointerButtons)) -> Self {
        let origins = mailbox.origins.borrow().clone();
        let latest = mailbox.latest.borrow().clone();
        for origin in origins {
            let pending_held = latest
                .iter()
                .find(|state| state.window == origin.window)
                .is_some_and(|state| state.held);
            if !origin.held && !pending_held {
                continue;
            }
            let input = PointerInput::from((origin.window, buttons));
            if let Err(error) = mailbox.sender.send(input) {
                let _ = mailbox.receiver.drain();
                mailbox.latest.send_replace(Vec::new());
                mailbox.reset.store(true, Ordering::Release);
                let _ = mailbox.sender.send(error.value);
            }
            mailbox.latest.send_modify(|states| {
                let _ = PendingWindowStateUpdated::from((states, input));
            });
        }
        Self
    }
}

pub struct PointerWindowTracked(pub bool);

impl From<(&PointerMailbox, Entity)> for PointerWindowTracked {
    fn from((mailbox, window): (&PointerMailbox, Entity)) -> Self {
        Self(
            mailbox.native_enabled.load(Ordering::Acquire)
                && mailbox
                    .origins
                    .borrow()
                    .iter()
                    .any(|origin| origin.window == window),
        )
    }
}
