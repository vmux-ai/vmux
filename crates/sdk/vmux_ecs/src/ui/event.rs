use std::marker::PhantomData;

use crate::channel::wire::{UiEvent as UiEventContract, UiEventSet};
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Message, MessageWriter, On, Resource};

use super::{UiEvent, UiIpcEventPlugin};

#[crate::phantom_default]
pub struct UiEventPlugin<M>(PhantomData<fn() -> M>);

#[derive(Resource)]
struct RegisteredUiEventMessage<M>(PhantomData<fn() -> M>);

impl<M> Plugin for UiEventPlugin<M>
where
    M: UiEventContract + UiEventSet + Message + Clone + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<M>::default())
            .add_message::<M>()
            .add_message::<UiEvent<M>>();
        if !app
            .world()
            .contains_resource::<RegisteredUiEventMessage<M>>()
        {
            app.insert_resource(RegisteredUiEventMessage::<M>(PhantomData))
                .add_observer(forward::<M>);
        }
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn forward<M: Message + Clone + Send + Sync + 'static>(
    trigger: On<UiEvent<M>>,
    mut messages: MessageWriter<M>,
    mut events: MessageWriter<UiEvent<M>>,
) {
    let event = trigger.event();
    messages.write(event.payload.clone());
    events.write(event.clone());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::channel::wire::{BinEvent, UiEventPermissions};
    use crate::ui::{
        UiIpcBlocked, UiIpcEpoch, UiIpcGeneration, UiIpcNavigationRevision, UiIpcPlugin, UiIpcSet,
        UiReceiveRaw,
    };
    use bevy_app::Update;
    use bevy_ecs::prelude::{Entity, IntoScheduleConfigs, MessageReader, ResMut};

    #[vmux_macro::ui_event(Eq)]
    #[derive(Message)]
    struct RenameBookmarkEvent {
        uuid: String,
        name: String,
    }

    #[derive(Resource, Default)]
    struct ReceivedPayloads(Vec<RenameBookmarkEvent>);

    #[derive(Resource, Default)]
    struct ReceivedTargeted(Vec<(Entity, RenameBookmarkEvent)>);

    fn collect_payloads(
        mut reader: MessageReader<RenameBookmarkEvent>,
        mut received: ResMut<ReceivedPayloads>,
    ) {
        for message in reader.read() {
            received.0.push(message.clone());
        }
    }

    fn collect_targeted(
        mut reader: MessageReader<UiEvent<RenameBookmarkEvent>>,
        mut received: ResMut<ReceivedTargeted>,
    ) {
        for event in reader.read() {
            received.0.push((event.page, event.payload.clone()));
        }
    }

    fn spawn_page(app: &mut App) -> Entity {
        let page = app
            .world_mut()
            .spawn((
                UiIpcGeneration(1),
                UiIpcNavigationRevision(1),
                UiIpcEpoch(1),
            ))
            .id();
        app.world_mut().spawn(UiEventPermissions {
            url: "app://bookmarks",
            owns_subtree: false,
            permissions: &[RenameBookmarkEvent::PERMISSION],
        });
        page
    }

    #[test]
    fn ui_event_plugin_delivers_payload_and_targeted_messages_without_custom_observers() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, UiEventPlugin::<RenameBookmarkEvent>::default()))
            .init_resource::<ReceivedPayloads>()
            .init_resource::<ReceivedTargeted>()
            .add_systems(
                Update,
                (collect_payloads, collect_targeted).after(UiIpcSet::Dispatch),
            );
        let page = spawn_page(&mut app);

        let payload = RenameBookmarkEvent {
            uuid: "bm-1".into(),
            name: "Docs".into(),
        };
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://bookmarks",
            (1, 1, 1),
            &payload,
        ));
        app.update();

        assert_eq!(
            app.world().resource::<ReceivedPayloads>().0,
            vec![payload.clone()]
        );
        assert_eq!(
            app.world().resource::<ReceivedTargeted>().0,
            vec![(page, payload)]
        );
    }

    #[test]
    fn ui_event_plugin_enforces_ipc_authority_and_blocking() {
        let mut app = App::new();
        app.add_plugins((UiIpcPlugin, UiEventPlugin::<RenameBookmarkEvent>::default()))
            .init_resource::<ReceivedPayloads>()
            .add_systems(Update, collect_payloads.after(UiIpcSet::Dispatch));
        let page = spawn_page(&mut app);

        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://other",
            (1, 1, 1),
            &RenameBookmarkEvent {
                uuid: "bm-1".into(),
                name: "Wrong Route".into(),
            },
        ));
        app.world_mut().entity_mut(page).insert(UiIpcBlocked);
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://bookmarks",
            (1, 1, 1),
            &RenameBookmarkEvent {
                uuid: "bm-2".into(),
                name: "Blocked".into(),
            },
        ));
        app.update();

        assert!(app.world().resource::<ReceivedPayloads>().0.is_empty());
    }

    #[test]
    fn duplicate_ui_event_plugin_registration_does_not_panic_or_double_deliver() {
        let mut app = App::new();
        app.add_plugins((
            UiIpcPlugin,
            UiEventPlugin::<RenameBookmarkEvent>::default(),
            UiEventPlugin::<RenameBookmarkEvent>::default(),
        ))
        .init_resource::<ReceivedPayloads>()
        .init_resource::<ReceivedTargeted>()
        .add_systems(
            Update,
            (collect_payloads, collect_targeted).after(UiIpcSet::Dispatch),
        );
        let page = spawn_page(&mut app);

        let payload = RenameBookmarkEvent {
            uuid: "bm-9".into(),
            name: "Once".into(),
        };
        app.world_mut().write_message(UiReceiveRaw::from_event(
            page,
            "app://bookmarks",
            (1, 1, 1),
            &payload,
        ));
        app.update();

        assert_eq!(app.world().resource::<ReceivedPayloads>().0.len(), 1);
        assert_eq!(app.world().resource::<ReceivedTargeted>().0.len(), 1);
    }
}
