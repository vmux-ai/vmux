use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, In};

use crate::FeatureBindingPlugin;
use crate::binding::ValidCommandBinding;

use super::definition::CommandDefinition;
use super::runtime::{CommandBindingRegistration, RegisteredCommandBinding};

pub struct CommandBindingPlugin {
    pub registrations: &'static [CommandBindingRegistration],
}

impl Plugin for CommandBindingPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        for registration in self.registrations {
            ValidCommandBinding::try_from(&registration.feature)
                .expect("valid command declaration binding");
            app.add_plugins(FeatureBindingPlugin::command(registration.feature));
            let type_id = (registration.type_id)();
            let owner = (registration.feature.owner)();
            let already_registered = app
                .world_mut()
                .query::<&RegisteredCommandBinding>()
                .iter(app.world())
                .any(|entry| entry.type_id == type_id && entry.owner == owner);
            if !already_registered {
                let attach = registration.attach;
                let bind = app.world_mut().register_system(
                    move |In((entity, definition)): In<(Entity, CommandDefinition)>,
                          mut commands: Commands| {
                        attach(entity, &definition, &mut commands);
                    },
                );
                app.world_mut().spawn(RegisteredCommandBinding {
                    type_id,
                    owner,
                    bind,
                });
            }
        }
    }
}
