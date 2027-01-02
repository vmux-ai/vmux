use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, EntityEvent, On, Resource};
use rkyv::Archive;

use crate::channel::wire::{UiEvent as UiEventContract, UiEventSet};
use crate::ui::{UiEvent, UiIpcEventPlugin};

pub struct UiEventTriggerPlugin<E, T> {
    pub map: fn(Entity, &E) -> T,
}

#[derive(Resource)]
struct RegisteredUiEventTrigger<E, T>(PhantomData<fn() -> (E, T)>);

impl<E, T> Plugin for UiEventTriggerPlugin<E, T>
where
    E: UiEventContract + UiEventSet + Archive + Send + Sync + 'static,
    T: EntityEvent + Send + Sync + 'static,
    for<'a> T::Trigger<'a>: Default,
{
    fn build(&self, app: &mut App) {
        let map = self.map;
        app.add_plugins(UiIpcEventPlugin::<E>::default());
        if !app
            .world()
            .contains_resource::<RegisteredUiEventTrigger<E, T>>()
        {
            app.insert_resource(RegisteredUiEventTrigger::<E, T>(PhantomData))
                .add_observer(move |trigger: On<UiEvent<E>>, mut commands: Commands| {
                    commands.trigger(map(trigger.event_target(), &trigger.event().payload));
                });
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::wire::{BinEvent, UiEventPermissions};
    use crate::ui::{
        UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiReceiveRaw,
    };
    use bevy_ecs::prelude::ResMut;

    #[vmux_macro::ui_event(Eq)]
    struct WirePingRequest {
        value: u32,
    }

    #[derive(EntityEvent, Clone, Debug, PartialEq, Eq)]
    struct HeadlessPingRequest {
        #[event_target]
        page: Entity,
        value: u32,
    }

    #[derive(Resource, Default)]
    struct Received(Vec<(Entity, u32)>);

    fn collect(trigger: On<HeadlessPingRequest>, mut received: ResMut<Received>) {
        received
            .0
            .push((trigger.event().page, trigger.event().value));
    }

    #[test]
    fn ui_event_trigger_plugin_maps_ipc_to_entity_event_idempotently() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            UiEventTriggerPlugin::<WirePingRequest, HeadlessPingRequest> {
                map: |page, payload| HeadlessPingRequest {
                    page,
                    value: payload.value,
                },
            },
            UiEventTriggerPlugin::<WirePingRequest, HeadlessPingRequest> {
                map: |page, payload| HeadlessPingRequest {
                    page,
                    value: payload.value,
                },
            },
        ))
        .init_resource::<Received>()
        .add_observer(collect);

        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://ping",
            owns_subtree: false,
            permissions: &[WirePingRequest::PERMISSION],
        });

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://ping",
            (1, 1, 1),
            &WirePingRequest { value: 7 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://denied",
            (1, 1, 1),
            &WirePingRequest { value: 9 },
        ));
        app.update();

        assert_eq!(app.world().resource::<Received>().0, vec![(page, 7)]);
    }
}
