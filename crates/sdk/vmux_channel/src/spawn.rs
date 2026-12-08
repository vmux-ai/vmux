use std::task::Waker;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

use crate::queue::{Channel, ChannelSendError, RawReceiver, RawSender};
use crate::{AsyncChannelPlugin, ChannelDrain, ChannelSet, ChannelWake};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpawnMode;

impl<B: Bundle> AsyncChannelPlugin<B, SpawnMode> {
    pub fn bounded(mut self, capacity: usize) -> Self {
        self.capacity = Some(capacity);
        self
    }

    pub fn components(mut self) -> Self {
        self.resource = false;
        self
    }
}

impl<B: Bundle> Plugin for AsyncChannelPlugin<B, SpawnMode> {
    fn build(&self, app: &mut App) {
        app.configure_sets(PreUpdate, (ChannelSet::BindWake, ChannelSet::Drain).chain());
        if self.resource
            && !app.world().contains_resource::<SpawnChannel<B>>()
            && !app.world().contains_resource::<SpawnSender<B>>()
        {
            let (sender, channel) = match self.capacity {
                Some(capacity) => SpawnChannelOps::<B>::bounded(capacity),
                None => SpawnChannelOps::<B>::unbounded(),
            };
            app.insert_resource(sender).insert_resource(channel);
        }
        app.add_systems(
            PreUpdate,
            (
                bind_wake::<B>.in_set(ChannelSet::BindWake),
                drain::<B>
                    .in_set(ChannelSet::Drain)
                    .in_set(ChannelDrain::of::<B>()),
            ),
        );
    }
}

#[derive(Resource)]
pub struct SpawnSender<B: Bundle> {
    sender: RawSender<B>,
}

impl<B: Bundle> Clone for SpawnSender<B> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

pub struct SpawnSenderOps<'a, B: Bundle>(pub &'a SpawnSender<B>);

impl<B: Bundle> SpawnSenderOps<'_, B> {
    pub fn send(&self, bundle: B) -> Result<(), ChannelSendError<B>> {
        self.0.sender.send(bundle)
    }

    pub fn is_closed(&self) -> bool {
        self.0.sender.is_closed()
    }

    pub fn bind_waker(&self, waker: Waker) {
        self.0.sender.bind_custom_waker(waker);
    }
}

#[derive(Resource)]
#[component(on_insert = bind_inserted_resource_wake::<B>)]
pub struct SpawnChannel<B: Bundle> {
    receiver: RawReceiver<B>,
}

pub struct SpawnChannelOps<'a, B: Bundle>(pub &'a SpawnChannel<B>);

impl<B: Bundle> SpawnChannelOps<'_, B> {
    pub fn unbounded() -> (SpawnSender<B>, SpawnChannel<B>) {
        let (sender, receiver) = Channel::open(None, None);
        (SpawnSender { sender }, SpawnChannel { receiver })
    }

    pub fn bounded(capacity: usize) -> (SpawnSender<B>, SpawnChannel<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (SpawnSender { sender }, SpawnChannel { receiver })
    }

    pub fn unbounded_with_waker(waker: Waker) -> (SpawnSender<B>, SpawnChannel<B>) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (SpawnSender { sender }, SpawnChannel { receiver })
    }

    pub fn bounded_with_waker(capacity: usize, waker: Waker) -> (SpawnSender<B>, SpawnChannel<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (SpawnSender { sender }, SpawnChannel { receiver })
    }

    pub fn close(&self) {
        self.0.receiver.close();
    }

    pub fn close_and_clear(&self) {
        self.0.receiver.close_and_clear();
    }

    pub fn is_disconnected(&self) -> bool {
        self.0.receiver.is_disconnected()
    }
}

#[derive(Component)]
#[component(on_insert = bind_inserted_wake::<B>)]
pub struct SpawnReceiver<B: Bundle> {
    receiver: RawReceiver<B>,
}

pub struct SpawnReceiverOps<'a, B: Bundle>(pub &'a SpawnReceiver<B>);

impl<B: Bundle> SpawnReceiverOps<'_, B> {
    pub fn unbounded() -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(None, None);
        (SpawnSender { sender }, SpawnReceiver { receiver })
    }

    pub fn bounded(capacity: usize) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (SpawnSender { sender }, SpawnReceiver { receiver })
    }

    pub fn unbounded_with_waker(waker: Waker) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (SpawnSender { sender }, SpawnReceiver { receiver })
    }

    pub fn bounded_with_waker(capacity: usize, waker: Waker) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (SpawnSender { sender }, SpawnReceiver { receiver })
    }

    pub fn close(&self) {
        self.0.receiver.close();
    }

    pub fn close_and_clear(&self) {
        self.0.receiver.close_and_clear();
    }

    pub fn is_disconnected(&self) -> bool {
        self.0.receiver.is_disconnected()
    }
}

fn bind_inserted_resource_wake<B: Bundle>(world: DeferredWorld, context: HookContext) {
    if let Some(wake) = world
        .get_resource::<ChannelWake>()
        .map(|wake| wake.0.clone())
        && let Some(channel) = world.get::<SpawnChannel<B>>(context.entity)
    {
        channel.receiver.bind_auto_waker(&wake);
    }
}

fn bind_inserted_wake<B: Bundle>(world: DeferredWorld, context: HookContext) {
    if let Some(wake) = world
        .get_resource::<ChannelWake>()
        .map(|wake| wake.0.clone())
        && let Some(channel) = world.get::<SpawnReceiver<B>>(context.entity)
    {
        channel.receiver.bind_auto_waker(&wake);
    }
}

fn bind_wake<B: Bundle>(
    wake: Option<Res<ChannelWake>>,
    resource: Option<Res<SpawnChannel<B>>>,
    components: Query<&SpawnReceiver<B>>,
) {
    let Some(wake) = wake else {
        return;
    };
    if let Some(channel) = resource {
        channel.receiver.bind_auto_waker(&wake.0);
    }
    for channel in &components {
        channel.receiver.bind_auto_waker(&wake.0);
    }
}

fn drain<B: Bundle>(
    resource: Option<Res<SpawnChannel<B>>>,
    components: Query<&SpawnReceiver<B>>,
    mut commands: Commands,
) {
    if let Some(channel) = resource {
        let (items, _) = channel.receiver.drain_all();
        for item in items {
            commands.spawn(item);
        }
    }
    for channel in &components {
        let (items, _) = channel.receiver.drain_all();
        for item in items {
            commands.spawn(item);
        }
    }
}
