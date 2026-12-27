use std::collections::HashMap;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::{MessageCursor, Messages};
use bevy_ecs::prelude::{Component, Entity, In, IntoScheduleConfigs, Name, Resource, With, World};
use bevy_ecs::system::SystemId;
use vmux_api::{BinEvent, PageReady, UiEventPermissions};

pub use event::UiEventPlugin;
pub use registry::UiIpcEventPlugin;
pub use surface::{
    UiEmitEvent, UiEmitJsonEvent, UiEmitPayload, UiEmitReceipt, UiEvent, UiIpcBlocked, UiIpcEpoch,
    UiIpcGeneration, UiIpcNavigationRevision, UiIpcReady, UiPageActivated, UiPageReady,
    UiReceiveRaw, UiSurface, UiWireFormat,
};

mod event;
mod registry;
mod surface;

#[crate::system_set]
pub enum UiIpcSet {
    Sync,
    Dispatch,
}

#[derive(Component, Default)]
struct UiReceiveCursor(MessageCursor<UiReceiveRaw>);

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct RegisteredUiPermissions(pub Vec<&'static [&'static str]>);

#[derive(Resource, Default)]
pub(super) struct UiEventDispatchers(
    pub(super) HashMap<&'static str, SystemId<In<UiReceiveRaw>, ()>>,
);

pub struct UiIpcPlugin;

impl Plugin for UiIpcPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::FrameSchedulePlugin)
            .register_type::<UiEmitEvent>()
            .register_type::<UiWireFormat>()
            .init_resource::<RegisteredUiPermissions>()
            .init_resource::<UiEventDispatchers>()
            .add_message::<UiReceiveRaw>()
            .configure_sets(Update, (UiIpcSet::Sync, UiIpcSet::Dispatch).chain())
            .add_systems(Update, dispatch.in_set(UiIpcSet::Dispatch));
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<UiReceiveCursor>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("UI receive cursor"), UiReceiveCursor::default()));
        }
    }
}

fn dispatch(world: &mut World) {
    let cursor_entity = world
        .query_filtered::<Entity, With<UiReceiveCursor>>()
        .iter(world)
        .next()
        .unwrap_or_else(|| {
            world
                .spawn((Name::new("UI receive cursor"), UiReceiveCursor::default()))
                .id()
        });
    let mut cursor = world
        .entity_mut(cursor_entity)
        .take::<UiReceiveCursor>()
        .unwrap_or_default();
    let batch: Vec<UiReceiveRaw> = world
        .get_resource::<Messages<UiReceiveRaw>>()
        .map(|messages| cursor.0.read(messages).cloned().collect())
        .unwrap_or_default();
    world.entity_mut(cursor_entity).insert(cursor);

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
                generation != 0
                    && revision != 0
                    && epoch != 0
                    && event.generation == generation
                    && event.navigation_revision == revision
                    && event.ipc_epoch == epoch
            }) && {
                let mut query = world.query::<&UiEventPermissions>();
                query.iter(world).any(|page| {
                    vmux_api::RoutePattern::new(page.url, page.owns_subtree)
                        .matches(&event.page_url)
                })
            };
            let decoded = UiEvent::<PageReady>::try_from(&event).is_ok();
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

    fn spawn_page(app: &mut App, generation: u64, revision: u64, epoch: u64) -> Entity {
        app.world_mut()
            .spawn((
                UiIpcGeneration(generation),
                UiIpcNavigationRevision(revision),
                UiIpcEpoch(epoch),
            ))
            .id()
    }

    #[test]
    fn ui_emit_event_round_trips_and_tracks_receipt() {
        let original = HostSample { value: 42 };
        let event =
            UiEmitEvent::from_event::<HostSample, _>(Entity::PLACEHOLDER, (3, 5, 7), &original);
        let receipt = event.receipt.clone();
        assert!(!receipt.delivered());
        assert_eq!(event.id, HostSample::id());
        assert_eq!(event.permission, HostSample::PERMISSION);
        assert!(
            (event.generation == 3
                && event.navigation_revision == 5
                && event.ipc_epoch == 7
                && 3 != 0
                && 5 != 0
                && 7 != 0)
        );
        assert!(
            !(event.generation == 3
                && event.navigation_revision == 6
                && event.ipc_epoch == 7
                && 3 != 0
                && 6 != 0
                && 7 != 0)
        );
        assert!(
            !(event.generation == 0
                && event.navigation_revision == 5
                && event.ipc_epoch == 7
                && 0 != 0
                && 5 != 0
                && 7 != 0)
        );
        event.receipt.mark_delivered();
        assert!(receipt.delivered());
        let decoded = rkyv::from_bytes::<HostSample, rkyv::rancor::Error>(event.payload.bytes())
            .expect("decode");
        assert_eq!(decoded, original);
    }

    #[test]
    fn ui_emit_event_owned_exposes_typed_payload_and_lazily_serializes_bytes() {
        let original = HostSample { value: 99 };
        let event = UiEmitEvent::from_owned::<HostSample, _>(
            Entity::PLACEHOLDER,
            (1, 2, 3),
            original.clone(),
        );
        let typed = event
            .payload
            .typed()
            .and_then(|value| value.downcast_ref::<HostSample>())
            .expect("typed payload");
        assert_eq!(*typed, original);
        let decoded = rkyv::from_bytes::<HostSample, rkyv::rancor::Error>(event.payload.bytes())
            .expect("decode");
        assert_eq!(decoded, original);
    }

    #[test]
    fn ui_ipc_event_plugin_enforces_authority_blocking_and_permissions() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, UiIpcEventPlugin::<IncrementEvent>::default()))
            .init_resource::<Received>()
            .init_resource::<ReadyCount>()
            .add_observer(on_increment)
            .add_observer(on_ready);
        let page = spawn_page(&mut app, 2, 4, 1);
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
            UiIpcPlugin,
            UiIpcEventPlugin::<IncrementEvent>::default(),
            UiIpcEventPlugin::<LabelEvent>::default(),
        ))
        .init_resource::<OrderedLog>()
        .add_observer(on_increment_log)
        .add_observer(on_label_log);
        let page = spawn_page(&mut app, 1, 1, 1);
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
        app.add_plugins((UiIpcPlugin, UiIpcEventPlugin::<IncrementEvent>::default()))
            .init_resource::<Received>()
            .init_resource::<ReadyCount>()
            .add_observer(on_increment_block_page)
            .add_observer(on_ready);
        let page = spawn_page(&mut app, 1, 1, 1);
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
        app.add_plugins((
            UiIpcPlugin,
            UiIpcEventPlugin::<(IncrementEvent, LabelEvent)>::default(),
        ))
        .init_resource::<OrderedLog>()
        .add_observer(on_increment_log)
        .add_observer(on_label_log);
        let page = spawn_page(&mut app, 1, 1, 1);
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
        let unregistered = spawn_page(&mut app, 1, 1, 1);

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
