use std::any::TypeId;
use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Commands, Entity, In};
use vmux_feature::{FeatureBindingAppExt, FeatureCommandBinding};

use super::definition::{CommandBinding, CommandDefinition, RegisteredCommandBinding};

pub struct CommandBindingPlugin<T: CommandBinding + FeatureCommandBinding>(PhantomData<fn() -> T>);

impl<T: CommandBinding + FeatureCommandBinding> Default for CommandBindingPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T: CommandBinding + FeatureCommandBinding> Plugin for CommandBindingPlugin<T> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        T::REGISTRATION
            .validate()
            .expect("valid command declaration binding");
        app.register_feature_command_binding::<T>();
        let type_id = TypeId::of::<T>();
        let owner = T::REGISTRATION.owner();
        let already_registered = app
            .world_mut()
            .query::<&RegisteredCommandBinding>()
            .iter(app.world())
            .any(|entry| entry.type_id == type_id && entry.owner == owner);
        if !already_registered {
            let bind = app.world_mut().register_system(
                |In((entity, definition)): In<(Entity, CommandDefinition)>,
                 mut commands: Commands| {
                    if let Some(bundle) = T::for_command(&definition.id) {
                        commands.entity(entity).insert(bundle);
                    }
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
