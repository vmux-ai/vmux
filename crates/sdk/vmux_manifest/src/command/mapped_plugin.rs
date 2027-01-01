use std::any::TypeId;
use std::marker::PhantomData;

use bevy_app::{App, Plugin};
use bevy_ecs::error::{BevyError, Result as EcsResult};
use bevy_ecs::prelude::{Commands, Entity, In, Message, On};

use crate::manifest::FeatureId;

use super::definition::{CommandDefinition, CommandDispatch, CommandInvocation};
use super::runtime::{CommandMessage, RegisteredCommandMessage};

pub struct MappedCommandPlugin<T: Message, M: 'static> {
    pub ids: &'static [&'static str],
    pub map: fn(&CommandInvocation) -> Option<T>,
    pub owner: PhantomData<fn() -> M>,
}

impl<T: Message, M: 'static> Plugin for MappedCommandPlugin<T, M> {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        let type_id = TypeId::of::<T>();
        let owner = FeatureId(TypeId::of::<M>());
        let ids = Some(self.ids);
        let already_registered = app
            .world_mut()
            .query::<&RegisteredCommandMessage>()
            .iter(app.world())
            .any(|entry| entry.type_id == type_id && entry.owner == owner && entry.ids == ids);
        if !already_registered {
            let map = self.map;
            let bind = app.world_mut().register_system(
                move |In((entity, _)): In<(Entity, CommandDefinition)>, mut commands: Commands| {
                    commands.entity(entity).insert(CommandMessage).observe(
                        move |trigger: On<CommandDispatch>, mut commands: Commands| -> EcsResult {
                            let invocation = &trigger.event().invocation;
                            let Some(message) = map(invocation) else {
                                return Err(BevyError::warning(format!(
                                    "command '{}' message rejected its registered definition",
                                    invocation.id
                                )));
                            };
                            commands.write_message(message);
                            Ok(())
                        },
                    );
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
