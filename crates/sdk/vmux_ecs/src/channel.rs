use std::any::TypeId;
use std::fmt;
use std::future::poll_fn;
use std::marker::PhantomData;
use std::ops::Deref;
use std::sync::Weak;
use std::task::{Poll, Waker};

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

pub use message::{MessageChannel, MessageMode, MessageSender, MessageSenderHandle};
use queue::{Channel, RawReceiver, RawSender};
pub use queue::{ChannelSendError, ChannelSendErrorKind};
pub use spawn::{SpawnChannel, SpawnMode, SpawnQueue, SpawnReceiver, SpawnSender};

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
#[cfg(feature = "contracts")]
pub mod wire;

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
    pub(crate) sender: RawSender<T>,
}

impl<T: Send + Sync + 'static> fmt::Debug for ChannelSender<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChannelSender")
            .finish_non_exhaustive()
    }
}

impl<T: Send + Sync + 'static> Clone for ChannelSender<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

impl<T: Send + Sync + 'static> ChannelSender<T> {
    pub fn unbounded() -> (Self, AsyncChannel<T>) {
        let (sender, receiver) = Channel::open(None, None);
        (Self { sender }, AsyncChannel(ChannelReceiver { receiver }))
    }

    pub fn bounded(capacity: usize) -> (Self, AsyncChannel<T>) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (Self { sender }, AsyncChannel(ChannelReceiver { receiver }))
    }

    pub fn unbounded_with_waker(waker: Waker) -> (Self, AsyncChannel<T>) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (Self { sender }, AsyncChannel(ChannelReceiver { receiver }))
    }

    pub fn bounded_with_waker(capacity: usize, waker: Waker) -> (Self, AsyncChannel<T>) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (Self { sender }, AsyncChannel(ChannelReceiver { receiver }))
    }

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

pub struct ChannelReceiver<T: Send + Sync + 'static> {
    receiver: RawReceiver<T>,
}

impl<T: Send + Sync + 'static> fmt::Debug for ChannelReceiver<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChannelReceiver")
            .finish_non_exhaustive()
    }
}

impl<T: Send + Sync + 'static> ChannelReceiver<T> {
    pub fn try_recv(&self) -> Option<T> {
        self.receiver.try_recv()
    }

    pub async fn recv(&self) -> Option<T> {
        poll_fn(|cx| {
            if let Some(item) = self.receiver.try_recv() {
                return Poll::Ready(Some(item));
            }
            if self.receiver.is_disconnected() {
                return Poll::Ready(None);
            }
            self.receiver.bind_auto_waker(cx.waker());
            if let Some(item) = self.receiver.try_recv() {
                return Poll::Ready(Some(item));
            }
            if self.receiver.is_disconnected() {
                return Poll::Ready(None);
            }
            Poll::Pending
        })
        .await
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

#[derive(Component)]
#[component(on_insert = clear_closed::<T>)]
pub struct AsyncChannel<T: Send + Sync + 'static>(pub ChannelReceiver<T>);

impl<T: Send + Sync + 'static> Deref for AsyncChannel<T> {
    type Target = ChannelReceiver<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(EntityEvent)]
pub struct ChannelReceived<T: Send + Sync + 'static> {
    #[event_target]
    pub entity: Entity,
    pub item: Option<T>,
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
        if !current.0.receiver.same_channel(&expected) {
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
        if !current.0.receiver.same_channel(&expected) {
            return;
        }
        world
            .entity_mut(self.entity)
            .insert(ChannelClosed::<T>::default());
    }
}

fn clear_closed<T: Send + Sync + 'static>(mut world: DeferredWorld, context: HookContext) {
    if let Some(wake) = world
        .get_resource::<ChannelWake>()
        .map(|wake| wake.0.clone())
        && let Some(channel) = world.get::<AsyncChannel<T>>(context.entity)
    {
        channel.0.receiver.bind_auto_waker(&wake);
    }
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
        channel.0.receiver.bind_auto_waker(&wake.0);
    }
}

fn drain_entities<T: Send + Sync + 'static>(
    channels: Query<(Entity, &AsyncChannel<T>, Has<ChannelClosed<T>>)>,
    mut commands: Commands,
) {
    for (entity, channel, closed) in &channels {
        let (items, disconnected) = channel.0.receiver.drain_all();
        let identity = channel.0.receiver.downgrade();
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

#[cfg(test)]
mod on_insert_wake_tests {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::task::{Wake, Waker};

    use super::*;

    struct CounterWake(AtomicUsize);

    impl Wake for CounterWake {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn wake_by_ref(self: &Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[derive(Component)]
    struct Ping;

    #[test]
    fn async_channel_and_spawn_receiver_bind_channel_wake_on_insert() {
        let counter = Arc::new(CounterWake(AtomicUsize::new(0)));
        let mut world = World::new();
        world.insert_resource(ChannelWake(Waker::from(counter.clone())));

        let (tx_async, rx_async) = ChannelSender::<u32>::unbounded();
        world.spawn(rx_async);
        tx_async.send(1).unwrap();
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);

        let (tx_spawn, rx_spawn) = SpawnQueue::<Ping>::unbounded();
        world.spawn(rx_spawn);
        tx_spawn.send(Ping).unwrap();
        assert_eq!(counter.0.load(Ordering::Relaxed), 2);
    }
}
