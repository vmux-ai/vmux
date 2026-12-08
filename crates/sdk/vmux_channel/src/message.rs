use std::task::Waker;

use bevy_app::{App, Plugin, PreUpdate};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;

use crate::queue::{Channel, ChannelSendError, RawReceiver, RawSender};
use crate::{AsyncChannelPlugin, ChannelDrain, ChannelSet, ChannelWake};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageMode;

impl<M: Message> AsyncChannelPlugin<M, MessageMode> {
    pub fn bounded(mut self, capacity: usize) -> Self {
        self.capacity = Some(capacity);
        self
    }
}

impl<M: Message> Plugin for AsyncChannelPlugin<M, MessageMode> {
    fn build(&self, app: &mut App) {
        app.add_message::<M>()
            .configure_sets(PreUpdate, (ChannelSet::BindWake, ChannelSet::Drain).chain());
        if !app.world().contains_resource::<MessageChannel<M>>()
            && !app.world().contains_resource::<MessageSender<M>>()
        {
            let (sender, channel) = match self.capacity {
                Some(capacity) => MessageChannelOps::<M>::bounded(capacity),
                None => MessageChannelOps::<M>::unbounded(),
            };
            app.insert_resource(sender).insert_resource(channel);
        }
        app.add_systems(
            PreUpdate,
            (
                bind_wake::<M>.in_set(ChannelSet::BindWake),
                drain::<M>
                    .in_set(ChannelSet::Drain)
                    .in_set(ChannelDrain::of::<M>()),
            ),
        );
    }
}

#[derive(Resource)]
pub struct MessageSender<M: Message> {
    sender: RawSender<M>,
}

impl<M: Message> Clone for MessageSender<M> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
        }
    }
}

pub struct MessageSenderOps<'a, M: Message>(pub &'a MessageSender<M>);

impl<M: Message> MessageSenderOps<'_, M> {
    pub fn send(&self, message: M) -> Result<(), ChannelSendError<M>> {
        self.0.sender.send(message)
    }

    pub fn callback<E>(
        &self,
        map: impl Fn(E) -> M + Send + Sync + 'static,
    ) -> impl Fn(E) + Send + Sync + 'static {
        let sender = self.0.clone();
        move |event| {
            let _ = MessageSenderOps(&sender).send(map(event));
        }
    }

    pub fn is_closed(&self) -> bool {
        self.0.sender.is_closed()
    }

    pub fn bind_waker(&self, waker: Waker) {
        self.0.sender.bind_custom_waker(waker);
    }
}

#[derive(Resource)]
#[component(on_insert = bind_inserted_wake::<M>)]
pub struct MessageChannel<M: Message> {
    receiver: RawReceiver<M>,
}

pub struct MessageChannelOps<'a, M: Message>(pub &'a MessageChannel<M>);

impl<M: Message> MessageChannelOps<'_, M> {
    pub fn unbounded() -> (MessageSender<M>, MessageChannel<M>) {
        let (sender, receiver) = Channel::open(None, None);
        (MessageSender { sender }, MessageChannel { receiver })
    }

    pub fn bounded(capacity: usize) -> (MessageSender<M>, MessageChannel<M>) {
        let (sender, receiver) = Channel::open(Some(capacity), None);
        (MessageSender { sender }, MessageChannel { receiver })
    }

    pub fn unbounded_with_waker(waker: Waker) -> (MessageSender<M>, MessageChannel<M>) {
        let (sender, receiver) = Channel::open(None, Some(waker));
        (MessageSender { sender }, MessageChannel { receiver })
    }

    pub fn bounded_with_waker(
        capacity: usize,
        waker: Waker,
    ) -> (MessageSender<M>, MessageChannel<M>) {
        let (sender, receiver) = Channel::open(Some(capacity), Some(waker));
        (MessageSender { sender }, MessageChannel { receiver })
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

fn bind_inserted_wake<M: Message>(world: DeferredWorld, context: HookContext) {
    if let Some(wake) = world
        .get_resource::<ChannelWake>()
        .map(|wake| wake.0.clone())
        && let Some(channel) = world.get::<MessageChannel<M>>(context.entity)
    {
        channel.receiver.bind_auto_waker(&wake);
    }
}

fn bind_wake<M: Message>(wake: Option<Res<ChannelWake>>, channel: Option<Res<MessageChannel<M>>>) {
    let (Some(wake), Some(channel)) = (wake, channel) else {
        return;
    };
    channel.receiver.bind_auto_waker(&wake.0);
}

fn drain<M: Message>(channel: Option<Res<MessageChannel<M>>>, mut writer: MessageWriter<M>) {
    let Some(channel) = channel else {
        return;
    };
    let (items, _) = channel.receiver.drain_all();
    for item in items {
        writer.write(item);
    }
}
