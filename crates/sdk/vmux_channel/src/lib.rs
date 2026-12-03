extern crate self as vmux_channel;

use std::any::TypeId;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Weak;
use std::task::Waker;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

pub use message::{MessageChannel, MessageMode, MessageSender};
use queue::{Channel, RawReceiver, RawSender};
pub use queue::{ChannelSendError, ChannelSendErrorKind};
pub use spawn::{SpawnChannel, SpawnMode, SpawnReceiver, SpawnSender};
pub use vmux_macro::channels;

#[doc(hidden)]
pub mod macro_support {
    pub use bevy_app::App;
    pub use bevy_ecs::bundle::Bundle;
}

mod message;
mod queue;
mod spawn;
#[cfg(test)]
mod tests;

#[derive(Resource, Clone)]
pub struct ChannelWake(pub Waker);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelMode;

pub struct AsyncChannelPlugin<T = (), Mode = ChannelMode> {
    pub(crate) capacity: Option<usize>,
    pub(crate) resource: bool,
    marker: PhantomData<fn() -> (T, Mode)>,
}

impl<T: Send + Sync + 'static> Default for AsyncChannelPlugin<T, ChannelMode> {
    fn default() -> Self {
        Self {
            capacity: None,
            resource: false,
            marker: PhantomData,
        }
    }
}

impl AsyncChannelPlugin<(), ChannelMode> {
    pub fn message<M: Message>() -> AsyncChannelPlugin<M, MessageMode> {
        AsyncChannelPlugin {
            capacity: None,
            resource: true,
            marker: PhantomData,
        }
    }

    pub fn spawn<B: Bundle>() -> AsyncChannelPlugin<B, SpawnMode> {
        AsyncChannelPlugin {
            capacity: None,
            resource: true,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> Plugin for AsyncChannelPlugin<T, ChannelMode> {
    fn build(&self, app: &mut App) {
        app.configure_sets(PreUpdate, (ChannelSet::BindWake, ChannelSet::Drain).chain())
            .add_systems(
                PreUpdate,
                (
                    bind_entity_wake::<T>.in_set(ChannelSet::BindWake),
                    drain_entities::<T>
                        .in_set(ChannelSet::Drain)
                        .in_set(ChannelDrain::of::<T>()),
                ),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ChannelSet {
    BindWake,
    Drain,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChannelDrain(TypeId);

impl ChannelDrain {
    pub fn of<T: Send + Sync + 'static>() -> Self {
        Self(TypeId::of::<T>())
    }
}

pub struct ChannelSender<T: Send + Sync + 'static> {
    sender: RawSender<T>,
}

impl<T: Send + Sync + 'static> Clone for ChannelSender<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

impl<T: Send + Sync + 'static> Drop for ChannelSender<T> {
    fn drop(&mut self) {}
}

impl<T: Send + Sync + 'static> ChannelSender<T> {
    pub fn send(&self, item: T) -> Result<(), ChannelSendError<T>> {
        self.sender.send(item)
    }

    pub fn is_closed(&self) -> bool {
        self.sender.is_closed()
    }

    pub fn bind_waker(&self, waker: Waker) {
        self.sender.bind_custom_waker(waker);
    }
}

#[derive(Component)]
#[component(on_insert = clear_closed::<T>)]
pub struct AsyncChannel<T: Send + Sync + 'static> {
    receiver: RawReceiver<T>,
}

impl<T: Send + Sync + 'static> AsyncChannel<T> {
    pub fn unbounded() -> (ChannelSender<T>, Self) {
        let (sender, receiver) = Channel::open(None, None);
        (ChannelSender { sender }, Self { receiver })
    }

    pub fn bounded(capacity: usize) -> (ChannelSender<T>, Self) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (ChannelSender { sender }, Self { receiver })
    }

    pub fn unbounded_with_waker(waker: Waker) -> (ChannelSender<T>, Self) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (ChannelSender { sender }, Self { receiver })
    }

    pub fn bounded_with_waker(capacity: usize, waker: Waker) -> (ChannelSender<T>, Self) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (ChannelSender { sender }, Self { receiver })
    }

    pub fn try_recv(&self) -> Option<T> {
        self.receiver.try_recv()
    }

    pub fn drain(&self) -> Vec<T> {
        self.receiver.drain_all().0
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

#[derive(EntityEvent)]
pub struct ChannelReceived<T: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    item: Option<T>,
}

impl<T: Send + Sync + 'static> ChannelReceived<T> {
    pub fn get(&self) -> Option<&T> {
        self.item.as_ref()
    }

    pub fn take(&mut self) -> Option<T> {
        self.item.take()
    }
}

#[derive(Component)]
pub struct ChannelClosed<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Send + Sync + 'static> Default for ChannelClosed<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: Send + Sync + 'static> Clone for ChannelClosed<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: Send + Sync + 'static> Copy for ChannelClosed<T> {}

impl<T: Send + Sync + 'static> fmt::Debug for ChannelClosed<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ChannelClosed")
    }
}

impl<T: Send + Sync + 'static> PartialEq for ChannelClosed<T> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<T: Send + Sync + 'static> Eq for ChannelClosed<T> {}

struct DeliverEntityItem<T: Send + Sync + 'static> {
    entity: Entity,
    channel: Weak<Channel<T>>,
    item: T,
}

impl<T: Send + Sync + 'static> Command for DeliverEntityItem<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(expected) = self.channel.upgrade() else {
            return;
        };
        let Some(current) = world.get::<AsyncChannel<T>>(self.entity) else {
            return;
        };
        if !current.receiver.same_channel(&expected) {
            return;
        }
        world.trigger(ChannelReceived {
            entity: self.entity,
            item: Some(self.item),
        });
        world.flush();
    }
}

struct MarkChannelClosed<T: Send + Sync + 'static> {
    entity: Entity,
    channel: Weak<Channel<T>>,
}

impl<T: Send + Sync + 'static> Command for MarkChannelClosed<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Some(expected) = self.channel.upgrade() else {
            return;
        };
        let Some(current) = world.get::<AsyncChannel<T>>(self.entity) else {
            return;
        };
        if !current.receiver.same_channel(&expected) {
            return;
        }
        world
            .entity_mut(self.entity)
            .insert(ChannelClosed::<T>::default());
    }
}

fn clear_closed<T: Send + Sync + 'static>(mut world: DeferredWorld, context: HookContext) {
    world
        .commands()
        .entity(context.entity)
        .try_remove::<ChannelClosed<T>>();
}

fn bind_entity_wake<T: Send + Sync + 'static>(
    wake: Option<Res<ChannelWake>>,
    channels: Query<&AsyncChannel<T>>,
) {
    let Some(wake) = wake else {
        return;
    };
    for channel in &channels {
        channel.receiver.bind_auto_waker(&wake.0);
    }
}

type EntityChannels<'w, 's, T> =
    Query<'w, 's, (Entity, &'static AsyncChannel<T>, Has<ChannelClosed<T>>)>;

fn drain_entities<T: Send + Sync + 'static>(channels: EntityChannels<T>, mut commands: Commands) {
    for (entity, channel, closed) in &channels {
        let (items, disconnected) = channel.receiver.drain_all();
        let identity = channel.receiver.downgrade();
        for item in items {
            commands.queue(DeliverEntityItem {
                entity,
                channel: Weak::clone(&identity),
                item,
            });
        }
        if disconnected && !closed {
            commands.queue(MarkChannelClosed {
                entity,
                channel: identity,
            });
        }
    }
}
