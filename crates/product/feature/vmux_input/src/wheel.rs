use bevy::prelude::*;
use bevy::prelude::{App, MessageWriter, Plugin, Query, Window, With};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use vmux_api::input::KeyModifiers;

pub struct WheelPlugin;

impl Plugin for WheelPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<NativeWheelInput>()
            .add_systems(PreUpdate, receive.in_set(WheelInputSet));
        let world = app.world_mut();
        if world.query::<&WheelInbox>().iter(world).next().is_none() {
            world.spawn((Name::new("Wheel inbox"), WheelInbox::default()));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WheelInputSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WheelPhase {
    Begin,
    Changed,
    End,
    Cancel,
    Momentum,
    Unsupported,
}

#[derive(Message, Clone, Copy)]
pub struct NativeWheelInput {
    pub window: Option<Entity>,
    pub position: Vec2,
    pub delta: Vec2,
    pub phase: WheelPhase,
    pub at: Instant,
    pub has_native_event: bool,
    pub precise: bool,
    pub modifiers: KeyModifiers,
}

#[derive(Clone, Default)]
pub struct WheelQueue {
    pending: Arc<Mutex<VecDeque<NativeWheelInput>>>,
    lost: Arc<AtomicBool>,
}

impl WheelQueue {
    pub fn record(&self, input: NativeWheelInput) {
        let Ok(mut pending) = self.pending.try_lock() else {
            self.lost.store(true, Ordering::SeqCst);
            return;
        };
        if pending.len() == 256 {
            pending.clear();
            self.lost.store(true, Ordering::SeqCst);
            return;
        }
        pending.push_back(input);
    }
}

#[derive(Component, Clone, Default)]
pub struct WheelInbox {
    pub queue: WheelQueue,
}

fn receive(
    inboxes: Query<&WheelInbox>,
    windows: Query<(), With<Window>>,
    mut inputs: MessageWriter<NativeWheelInput>,
) {
    let Ok(inbox) = inboxes.single() else {
        return;
    };
    let (lost, pending) = {
        let mut pending = inbox
            .queue
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let lost = inbox.queue.lost.swap(false, Ordering::SeqCst);
        if lost {
            pending.clear();
        }
        (lost, std::mem::take(&mut *pending))
    };
    if lost {
        inputs.write(NativeWheelInput {
            window: None,
            position: Vec2::ZERO,
            delta: Vec2::ZERO,
            phase: WheelPhase::Cancel,
            at: Instant::now(),
            has_native_event: false,
            precise: false,
            modifiers: KeyModifiers::default(),
        });
    }
    for input in pending {
        if input.window.is_some_and(|window| !windows.contains(window)) {
            continue;
        }
        inputs.write(input);
    }
}
