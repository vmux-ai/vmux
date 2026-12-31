use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, EntityEvent, Message, MessageWriter, On, Resource};
use rkyv::Archive;

use crate::channel::wire::{UiEvent as UiEventContract, UiEventSet};
use crate::ui::{UiEvent, UiIpcEventPlugin};

pub struct UiEventMessagePlugin<E, M> {
    pub map: fn(Entity, &E) -> M,
}

#[derive(Resource)]
struct RegisteredUiEventMessage<E, M>(PhantomData<fn() -> (E, M)>);

impl<E, M> Plugin for UiEventMessagePlugin<E, M>
where
    E: UiEventContract + UiEventSet + Archive + Send + Sync + 'static,
    M: Message,
{
    fn build(&self, app: &mut App) {
        let map = self.map;
        app.add_plugins(UiIpcEventPlugin::<E>::default())
            .add_message::<M>();
        if !app
            .world()
            .contains_resource::<RegisteredUiEventMessage<E, M>>()
        {
            app.insert_resource(RegisteredUiEventMessage::<E, M>(PhantomData))
                .add_observer(
                    move |trigger: On<UiEvent<E>>, mut writer: MessageWriter<M>| {
                        writer.write(map(trigger.event_target(), &trigger.event().payload));
                    },
                );
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}
