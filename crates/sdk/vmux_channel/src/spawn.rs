use std::ops::Deref;
use std::task::Waker;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

use crate::queue::{Channel, RawReceiver};
use crate::{AsyncChannelPlugin, ChannelDrain, ChannelSender, ChannelSet, ChannelWake};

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
            let (sender, receiver) = Channel::<B>::open(self.capacity, None);
            app.insert_resource(SpawnSender(ChannelSender { sender }))
                .insert_resource(SpawnChannel { receiver });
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
pub struct SpawnSender<B: Bundle>(pub ChannelSender<B>);

impl<B: Bundle> Clone for SpawnSender<B> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<B: Bundle> Deref for SpawnSender<B> {
    type Target = ChannelSender<B>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource)]
#[component(on_insert = bind_inserted_resource_wake::<B>)]
pub struct SpawnChannel<B: Bundle> {
    receiver: RawReceiver<B>,
}

pub struct SpawnQueue<B: Bundle> {
    receiver: RawReceiver<B>,
}

impl<B: Bundle> SpawnQueue<B> {
    pub fn unbounded() -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(None, None);
        (
            SpawnSender(ChannelSender { sender }),
            SpawnReceiver(Self { receiver }),
        )
    }

    pub fn bounded(capacity: usize) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (
            SpawnSender(ChannelSender { sender }),
            SpawnReceiver(Self { receiver }),
        )
    }

    pub fn unbounded_with_waker(waker: Waker) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (
            SpawnSender(ChannelSender { sender }),
            SpawnReceiver(Self { receiver }),
        )
    }

    pub fn bounded_with_waker(capacity: usize, waker: Waker) -> (SpawnSender<B>, SpawnReceiver<B>) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (
            SpawnSender(ChannelSender { sender }),
            SpawnReceiver(Self { receiver }),
        )
    }

    pub fn close(&self) {
        self.receiver.close();
    }

    pub fn close_and_clear(&self) {
        self.receiver.close_and_clear();
    }

    pub fn is_disconnected(&self) -> bool {
        self.receiver.is_disconnected()
    }
}

#[derive(Component)]
#[component(on_insert = bind_inserted_wake::<B>)]
pub struct SpawnReceiver<B: Bundle>(pub SpawnQueue<B>);

impl<B: Bundle> Deref for SpawnReceiver<B> {
    type Target = SpawnQueue<B>;

    fn deref(&self) -> &Self::Target {
        &self.0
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
        channel.0.receiver.bind_auto_waker(&wake);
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
        channel.0.receiver.bind_auto_waker(&wake.0);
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
        let (items, _) = channel.0.receiver.drain_all();
        for item in items {
            commands.spawn(item);
        }
    }
}
