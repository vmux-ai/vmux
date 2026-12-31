use super::super::{
    AddRequest, MoveFolderRequest, MoveRequest, PinRequest, RemoveFolderRequest, RemoveRequest,
    ToggleFolderRequest, UnpinRequest,
};
use super::prompt::{NewFolderInputRequest, RenameInputRequest};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::OpenRequest;
use vmux_window::menu::{MenuSet, Selection};

pub(super) struct BookmarkMenuDispatchPlugin;

impl Plugin for BookmarkMenuDispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                forward_message::<OpenRequest>,
                forward_message::<AddRequest>,
                forward_message::<MoveRequest>,
                forward_message::<MoveFolderRequest>,
                forward_message::<PinRequest>,
                forward_message::<RemoveRequest>,
                forward_message::<RemoveFolderRequest>,
                forward_message::<ToggleFolderRequest>,
                forward_message::<UnpinRequest>,
                forward_message::<NewFolderInputRequest>,
                forward_message::<RenameInputRequest>,
            )
                .in_set(MenuSet::Dispatch),
        );
    }
}

#[derive(Component)]
pub(super) struct BookmarkMenuMessage<M: Message>(pub(super) M);

fn forward_message<M: Message + Clone>(
    mut selections: PopulatedMessageReader<Selection>,
    menu_messages: Query<&BookmarkMenuMessage<M>>,
    mut messages: MessageWriter<M>,
) {
    for selection in selections.read() {
        let Ok(message) = menu_messages.get(selection.0) else {
            continue;
        };
        messages.write(message.0.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::message::Messages;
    use vmux_window::menu::Entry;

    #[test]
    fn selected_menu_entity_forwards_each_typed_message() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<Selection>()
            .add_message::<PinRequest>()
            .add_message::<RemoveRequest>()
            .add_systems(
                Update,
                (
                    forward_message::<PinRequest>,
                    forward_message::<RemoveRequest>,
                ),
            );

        let selected = app
            .world_mut()
            .spawn((
                Entry {
                    id: None,
                    label: "selected".to_string(),
                    enabled: true,
                    accelerator: None,
                },
                BookmarkMenuMessage(PinRequest {
                    uuid: "pin".to_string(),
                }),
                BookmarkMenuMessage(RemoveRequest {
                    uuid: "remove".to_string(),
                }),
            ))
            .id();
        let disabled = app
            .world_mut()
            .spawn((
                Entry {
                    id: None,
                    label: "disabled".to_string(),
                    enabled: false,
                    accelerator: None,
                },
                BookmarkMenuMessage(PinRequest {
                    uuid: "disabled".to_string(),
                }),
            ))
            .id();

        app.world_mut().write_message(Selection(selected));
        app.world_mut().run_schedule(Update);

        let pins = app
            .world_mut()
            .resource_mut::<Messages<PinRequest>>()
            .drain()
            .collect::<Vec<_>>();
        let removes = app
            .world_mut()
            .resource_mut::<Messages<RemoveRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(pins, vec![PinRequest { uuid: "pin".into() }]);
        assert_eq!(
            removes,
            vec![RemoveRequest {
                uuid: "remove".into()
            }]
        );
        assert!(app.world().get_entity(selected).is_ok());
        assert!(app.world().get_entity(disabled).is_ok());
    }
}
