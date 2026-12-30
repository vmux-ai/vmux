use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, In};

use super::definition::CommandDefinition;
use super::runtime::{CommandMessageRegistration, RegisteredCommandMessage};

pub struct CommandMessagePlugin {
    pub registrations: &'static [CommandMessageRegistration],
}

impl Plugin for CommandMessagePlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        for registration in self.registrations {
            let type_id = (registration.type_id)();
            let owner = (registration.owner)();
            let ids = registration.ids;
            let already_registered = app
                .world_mut()
                .query::<&RegisteredCommandMessage>()
                .iter(app.world())
                .any(|entry| entry.type_id == type_id && entry.owner == owner && entry.ids == ids);
            if !already_registered {
                let attach = registration.attach;
                let bind = app.world_mut().register_system(
                    move |In((entity, definition)): In<(Entity, CommandDefinition)>,
                          mut commands: Commands| {
                        attach(entity, &definition, &mut commands);
                    },
                );
                app.world_mut().spawn(RegisteredCommandMessage {
                    type_id,
                    owner,
                    ids,
                    bind,
                });
            }
        }
    }
}
