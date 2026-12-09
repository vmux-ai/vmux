use std::collections::HashMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{MessageCursor, Messages};
use bevy_ecs::prelude::{In, IntoScheduleConfigs, Resource, World};
use bevy_ecs::system::SystemId;
use vmux_api::{BinEvent, PageReady, UiEventPermissions};

pub use registry::UiIpcEventPlugin;
pub use surface::{
    UiEmitEvent, UiEmitEventOps, UiEmitReceipt, UiEvent, UiIpcBlocked, UiIpcEpoch, UiIpcGeneration,
    UiIpcNavigationRevision, UiIpcReady, UiPageActivated, UiPageReady, UiReceiveRaw, UiSurface,
};

mod registry;
mod surface;

#[crate::system_set]
pub enum UiIpcSet {
    Sync,
    Dispatch,
}

#[derive(Resource, Default)]
struct UiReceiveCursor(MessageCursor<UiReceiveRaw>);

#[derive(Resource, Default)]
pub(super) struct UiEventDispatchers(
    pub(super) HashMap<&'static str, SystemId<In<UiReceiveRaw>, ()>>,
);

pub struct UiIpcPlugin;

impl Plugin for UiIpcPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<UiEmitEvent>()
            .init_resource::<UiReceiveCursor>()
            .init_resource::<UiEventDispatchers>()
            .add_message::<UiReceiveRaw>()
            .configure_sets(Update, (UiIpcSet::Sync, UiIpcSet::Dispatch).chain())
            .add_systems(Update, dispatch.in_set(UiIpcSet::Dispatch));
    }
}

fn dispatch(world: &mut World) {
    let mut cursor = world
        .remove_resource::<UiReceiveCursor>()
        .unwrap_or_default();
    let batch: Vec<UiReceiveRaw> = world
        .get_resource::<Messages<UiReceiveRaw>>()
        .map(|messages| cursor.0.read(messages).cloned().collect())
        .unwrap_or_default();
    world.insert_resource(cursor);

    for event in batch {
        if event.id == PageReady::id() {
            let authority = world.get_entity(event.page).ok().and_then(|entity| {
                Some((
                    entity.get::<UiIpcGeneration>()?.0,
                    entity.get::<UiIpcNavigationRevision>()?.0,
                    entity.get::<UiIpcEpoch>()?.0,
                ))
            });
            let allowed = authority.is_some_and(|(generation, revision, epoch)| {
                surface::UiReceiveRawOps(&event).matches_authority(generation, revision, epoch)
            }) && {
                let mut query = world.query::<&UiEventPermissions>();
                query.iter(world).any(|page| {
                    vmux_api::page::UiPermissionCheck(page).answers_for(&event.page_url)
                })
            };
            let decoded = if (event.payload.as_ptr() as usize)
                .is_multiple_of(std::mem::align_of::<<PageReady as rkyv::Archive>::Archived>())
            {
                rkyv::from_bytes::<PageReady, rkyv::rancor::Error>(&event.payload).is_ok()
            } else {
                let mut aligned = rkyv::util::AlignedVec::<16>::with_capacity(event.payload.len());
                aligned.extend_from_slice(&event.payload);
                rkyv::from_bytes::<PageReady, rkyv::rancor::Error>(&aligned).is_ok()
            };
            if allowed && decoded {
                world.trigger(UiPageReady { page: event.page });
                world.flush();
            }
            continue;
        }
        let system = world
            .resource::<UiEventDispatchers>()
            .0
            .get(event.id.as_str())
            .copied();
        if let Some(system) = system {
            let _ = world.run_system_with(system, event);
            world.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::{Commands, Entity, On, ResMut, Resource};

    #[vmux_api::host_event]
    struct HostSample {
        value: u32,
    }

    #[vmux_api::ui_event(Eq)]
    struct IncrementEvent {
        delta: i32,
    }

    #[vmux_api::ui_event(Eq)]
    struct LabelEvent {
        text: String,
    }

    #[derive(Resource, Default)]
    struct Received(Vec<i32>);

    #[derive(Resource, Default)]
    struct OrderedLog(Vec<String>);

    #[derive(Resource, Default)]
    struct ReadyCount(usize);

    fn on_increment(trigger: On<UiEvent<IncrementEvent>>, mut received: ResMut<Received>) {
        received.0.push(trigger.event().delta);
    }

    fn on_increment_log(trigger: On<UiEvent<IncrementEvent>>, mut log: ResMut<OrderedLog>) {
        log.0.push(format!("inc:{}", trigger.event().delta));
    }

    fn on_label_log(trigger: On<UiEvent<LabelEvent>>, mut log: ResMut<OrderedLog>) {
        log.0.push(format!("label:{}", trigger.event().text));
    }

    fn on_increment_block_page(
        trigger: On<UiEvent<IncrementEvent>>,
        mut received: ResMut<Received>,
        mut commands: Commands,
    ) {
        received.0.push(trigger.event().delta);
        commands.entity(trigger.event().page).insert(UiIpcBlocked);
    }

    fn on_ready(_: On<UiPageReady>, mut count: ResMut<ReadyCount>) {
        count.0 += 1;
    }

    #[test]
    fn ui_emit_event_round_trips_and_tracks_receipt() {
        let original = HostSample { value: 42 };
        let event = UiEmitEvent::encode::<HostSample, _>(Entity::PLACEHOLDER, (3, 5, 7), &original);
        let receipt = event.receipt.clone();
        assert!(!receipt.delivered());
        assert_eq!(event.id, HostSample::id());
        assert_eq!(event.permission, HostSample::PERMISSION);
        assert!(crate::ui::UiEmitEventOps(&event).matches_authority(3, 5, 7));
        assert!(!crate::ui::UiEmitEventOps(&event).matches_authority(3, 6, 7));
        assert!(!crate::ui::UiEmitEventOps(&event).matches_authority(0, 5, 7));
        event.receipt.mark_delivered();
        assert!(receipt.delivered());
        let decoded = rkyv::from_bytes::<HostSample, rkyv::rancor::Error>(
            crate::ui::UiEmitEventOps(&event).payload(),
        )
        .expect("decode");
        assert_eq!(decoded, original);
    }

    #[test]
    fn ui_emit_event_owned_exposes_typed_payload_and_lazily_serializes_bytes() {
        let original = HostSample { value: 99 };
        let event = UiEmitEvent::encode_owned::<HostSample, _>(
            Entity::PLACEHOLDER,
            (1, 2, 3),
            original.clone(),
        );
        let typed = crate::ui::UiEmitEventOps(&event)
            .typed_payload()
            .and_then(|value| value.downcast_ref::<HostSample>())
            .expect("typed payload");
        assert_eq!(*typed, original);
        let decoded = rkyv::from_bytes::<HostSample, rkyv::rancor::Error>(
            crate::ui::UiEmitEventOps(&event).payload(),
        )
        .expect("decode");
        assert_eq!(decoded, original);
    }

    #[test]
    fn ui_ipc_event_plugin_enforces_authority_blocking_and_permissions() {
        let mut app = App::new();
        app.add_plugins(UiIpcEventPlugin::<IncrementEvent>::default())
            .init_resource::<Received>()
            .init_resource::<ReadyCount>()
            .add_observer(on_increment)
            .add_observer(on_ready);
        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(2),
                UiIpcNavigationRevision(4),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://counter",
            owns_subtree: false,
            permissions: &[IncrementEvent::PERMISSION, PageReady::PERMISSION],
        });

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://counter",
            (2, 4, 1),
            &IncrementEvent { delta: 5 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://counter",
            (2, 3, 1),
            &IncrementEvent { delta: 99 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://other",
            (2, 4, 1),
            &IncrementEvent { delta: 88 },
        ));
        app.update();
        assert_eq!(app.world().resource::<Received>().0, vec![5]);

        app.world_mut().entity_mut(page).insert(UiIpcBlocked);
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://counter",
            (2, 4, 1),
            &IncrementEvent { delta: 7 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://counter",
            (2, 4, 1),
            &PageReady {},
        ));
        app.update();
        assert_eq!(app.world().resource::<Received>().0, vec![5]);
        assert_eq!(app.world().resource::<ReadyCount>().0, 1);
    }

    #[test]
    fn interleaved_event_types_keep_arrival_order() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcEventPlugin::<IncrementEvent>::default(),
            UiIpcEventPlugin::<LabelEvent>::default(),
        ))
        .init_resource::<OrderedLog>()
        .add_observer(on_increment_log)
        .add_observer(on_label_log);
        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://ordered",
            owns_subtree: false,
            permissions: &[IncrementEvent::PERMISSION, LabelEvent::PERMISSION],
        });

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://ordered",
            (1, 1, 1),
            &IncrementEvent { delta: 1 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://ordered",
            (1, 1, 1),
            &LabelEvent { text: "mid".into() },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://ordered",
            (1, 1, 1),
            &IncrementEvent { delta: 2 },
        ));
        app.update();
        assert_eq!(
            app.world().resource::<OrderedLog>().0,
            vec!["inc:1", "label:mid", "inc:2"]
        );
    }

    #[test]
    fn earlier_observer_invalidation_drops_later_events_in_same_batch() {
        let mut app = App::new();
        app.add_plugins(UiIpcEventPlugin::<IncrementEvent>::default())
            .init_resource::<Received>()
            .init_resource::<ReadyCount>()
            .add_observer(on_increment_block_page)
            .add_observer(on_ready);
        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://batch",
            owns_subtree: false,
            permissions: &[IncrementEvent::PERMISSION, PageReady::PERMISSION],
        });

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://batch",
            (1, 1, 1),
            &IncrementEvent { delta: 10 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://batch",
            (1, 1, 1),
            &IncrementEvent { delta: 20 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://batch",
            (1, 1, 1),
            &PageReady {},
        ));
        app.update();
        assert_eq!(app.world().resource::<Received>().0, vec![10]);
        assert_eq!(app.world().resource::<ReadyCount>().0, 1);
    }

    #[test]
    fn tuple_ui_ipc_event_plugin_dispatches_all_listed_events() {
        let mut app = App::new();
        app.add_plugins(UiIpcEventPlugin::<(IncrementEvent, LabelEvent)>::default())
            .init_resource::<OrderedLog>()
            .add_observer(on_increment_log)
            .add_observer(on_label_log);
        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://tuple",
            owns_subtree: false,
            permissions: &[IncrementEvent::PERMISSION, LabelEvent::PERMISSION],
        });

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://tuple",
            (1, 1, 1),
            &IncrementEvent { delta: 4 },
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://tuple",
            (1, 1, 1),
            &LabelEvent { text: "ok".into() },
        ));
        app.update();
        assert_eq!(
            app.world().resource::<OrderedLog>().0,
            vec!["inc:4", "label:ok"]
        );
    }

    #[test]
    fn page_ready_is_allowed_for_registered_pages_without_explicit_permission() {
        let mut app = App::new();
        app.add_plugins(UiIpcPlugin)
            .init_resource::<ReadyCount>()
            .add_observer(on_ready);
        let registered = app
            .world_mut()
            .spawn(UiSurface::new("app://registered/", "Registered", &[]))
            .id();
        let unregistered = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();

        app.world_mut().write_message(UiReceiveRaw::from_event(
            registered,
            "app://registered/",
            (1, 1, 1),
            &PageReady {},
        ));
        app.world_mut().write_message(UiReceiveRaw::from_event(
            unregistered,
            "app://unknown/",
            (1, 1, 1),
            &PageReady {},
        ));
        app.update();
        assert_eq!(app.world().resource::<ReadyCount>().0, 1);
    }
}
