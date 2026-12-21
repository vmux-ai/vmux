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
            let (sender, receiver) = Channel::<M>::open(self.capacity, None);
            app.insert_resource(MessageSender { sender })
                .insert_resource(MessageChannel { receiver });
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
    pub(crate) sender: RawSender<M>,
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
    pub(crate) receiver: RawReceiver<M>,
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
