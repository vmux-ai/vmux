use std::any::TypeId;
use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::error::{BevyError, Result as EcsResult};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemId;
use bevy_ecs::world::DeferredWorld;
use tracing::warn;
use vmux_api::JsonSchemaValueCheck;
use vmux_ecs::{CommandSet, DomainSet, PipelinePlugin};

use crate::manifest::{FeatureId, FeatureManifest};

use super::definition::{CommandDefinition, CommandDispatch, CommandInvocation};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriteCommandRequests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriteCommandBarSnapshots;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReadCommandRequests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DispatchCommandInvocations;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BindCommands;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct RegisterManifests;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct FlushManifests;

pub struct CommandRuntimePlugin;

impl Plugin for CommandRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((PipelinePlugin, super::menu::CommandMenuPlugin))
            .add_message::<CommandInvocation>()
            .configure_sets(
                Startup,
                (RegisterManifests, FlushManifests, BindCommands).chain(),
            )
            .add_systems(
                Startup,
                (
                    spawn.before(BindCommands),
                    register.in_set(RegisterManifests),
                    ApplyDeferred.in_set(FlushManifests),
                ),
            )
            .configure_sets(
                Update,
                (
                    WriteCommandRequests.in_set(DomainSet::Command),
                    DispatchCommandInvocations.after(DomainSet::Command),
                    CommandSet::WriteBarSnapshots,
                    CommandSet::ReadRequests,
                )
                    .chain(),
            )
            .configure_sets(
                Update,
                (
                    CommandSet::WriteBarSnapshots.before(DomainSet::Domain),
                    WriteCommandBarSnapshots.in_set(CommandSet::WriteBarSnapshots),
                    ReadCommandRequests.in_set(CommandSet::ReadRequests),
                ),
            )
            .add_systems(Startup, (bind, bind_message).in_set(BindCommands))
            .add_systems(
                Update,
                (
                    validate.run_if(any_with_component::<CommandDefinition>),
                    dispatch.run_if(on_message::<CommandInvocation>),
                    ApplyDeferred,
                )
                    .chain()
                    .in_set(DispatchCommandInvocations),
            );
    }
}

#[derive(Component, Clone, Copy, Default)]
pub struct CommandMessage;

#[derive(Component)]
#[require(CommandMessage)]
#[component(on_add = attach_message::<T>)]
pub struct CommandMessageBinding<T: Message + for<'a> TryFrom<&'a CommandInvocation>>(
    PhantomData<fn() -> T>,
);

impl<T: Message + for<'a> TryFrom<&'a CommandInvocation>> Default for CommandMessageBinding<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

fn attach_message<T>(mut world: DeferredWorld, context: HookContext)
where
    T: Message + for<'a> TryFrom<&'a CommandInvocation>,
{
    let entity = context.entity;
    world.commands().entity(entity).observe(forward::<T>);
}

fn forward<T>(trigger: On<CommandDispatch>, mut commands: Commands) -> EcsResult
where
    T: Message + for<'a> TryFrom<&'a CommandInvocation>,
{
    let invocation = &trigger.event().invocation;
    let Ok(message) = T::try_from(invocation) else {
        return Err(BevyError::warning(format!(
            "command '{}' message rejected its registered definition",
            invocation.id
        )));
    };
    commands.write_message(message);
    Ok(())
}

#[derive(Clone, Copy)]
pub struct CommandBindingRegistration {
    pub type_id: fn() -> TypeId,
    pub feature: crate::CommandBindingRegistration,
    pub attach: fn(Entity, &CommandDefinition, &mut Commands),
}

#[derive(Component, Clone, Copy)]
pub(crate) struct RegisteredCommandBinding {
    pub(crate) type_id: TypeId,
    pub(crate) owner: FeatureId,
    pub(crate) bind: SystemId<In<(Entity, CommandDefinition)>>,
}

#[derive(Component, Clone, Copy)]
pub(crate) struct RegisteredCommandMessage {
    pub(crate) type_id: TypeId,
    pub(crate) owner: FeatureId,
    pub(crate) ids: Option<&'static [&'static str]>,
    pub(crate) bind: SystemId<In<(Entity, CommandDefinition)>>,
}

#[derive(Clone, Copy)]
pub struct CommandMessageRegistration {
    pub type_id: fn() -> TypeId,
    pub owner: fn() -> FeatureId,
    pub ids: Option<&'static [&'static str]>,
    pub attach: fn(Entity, &CommandDefinition, &mut Commands),
}

fn bind(
    definitions: Query<(Entity, &CommandDefinition, &ChildOf)>,
    owners: Query<&FeatureId>,
    bindings: Query<&RegisteredCommandBinding>,
    mut commands: Commands,
) {
    for (entity, definition, parent) in &definitions {
        let Ok(owner) = owners.get(parent.parent()) else {
            continue;
        };
        for binding in &bindings {
            if binding.owner == *owner {
                commands.run_system_with(binding.bind, (entity, definition.clone()));
            }
        }
    }
}

fn bind_message(
    definitions: Query<(Entity, &CommandDefinition, &ChildOf)>,
    owners: Query<&FeatureId>,
    registrations: Query<&RegisteredCommandMessage>,
    mut commands: Commands,
) {
    for (entity, definition, parent) in &definitions {
        let Ok(owner) = owners.get(parent.parent()) else {
            continue;
        };
        for registration in &registrations {
            if registration.owner != *owner {
                continue;
            }
            if let Some(ids) = registration.ids
                && !ids.contains(&definition.id.as_str())
            {
                continue;
            }
            commands.run_system_with(registration.bind, (entity, definition.clone()));
        }
    }
}

fn spawn(mut commands: Commands) {
    commands.spawn((
        Name::new("Command keymap"),
        super::shortcut::Keymap::default(),
    ));
}

fn register(manifests: Query<(Entity, &FeatureManifest)>, mut commands: Commands) {
    for (owner, manifest) in &manifests {
        for command in &manifest.commands {
            commands.spawn((CommandDefinition::from(command.clone()), ChildOf(owner)));
        }
    }
}

fn validate(
    added: Query<(Entity, &CommandDefinition), Added<CommandDefinition>>,
    definitions: Query<(Entity, &CommandDefinition)>,
    mut commands: Commands,
) {
    for (entity, definition) in &added {
        let mut ids = Vec::with_capacity(definition.aliases.len() + 1);
        ids.push(definition.id.clone());
        ids.extend(definition.aliases.iter().cloned());
        let mut unique_ids = HashSet::with_capacity(ids.len());
        for id in &ids {
            assert!(unique_ids.insert(id.as_str()), "duplicate command id: {id}");
            for (other_entity, other) in &definitions {
                assert!(
                    other_entity == entity
                        || (other.id != *id && !other.aliases.iter().any(|alias| alias == id)),
                    "duplicate command id: {id}"
                );
            }
        }
        commands
            .entity(entity)
            .insert(Name::new(definition.id.clone()));
    }
}

fn dispatch(
    mut invocations: MessageReader<CommandInvocation>,
    definitions: Query<(Entity, &CommandDefinition)>,
    mut commands: Commands,
) {
    for invocation in invocations.read() {
        let Some((command, definition)) = definitions.iter().find(|(_, definition)| {
            definition.id == invocation.id
                || definition
                    .aliases
                    .iter()
                    .any(|alias| alias == &invocation.id)
        }) else {
            continue;
        };
        let mut invocation = invocation.clone();
        invocation.id.clone_from(&definition.id);
        if let Some(mcp) = &definition.mcp
            && let Err(error) = <()>::try_from(JsonSchemaValueCheck(
                &mcp.input_schema,
                &invocation.arguments.0,
            ))
        {
            warn!(command = %definition.id, %error, "invalid command arguments");
            continue;
        }
        commands.trigger(CommandDispatch {
            command,
            invocation,
        });
    }
}

#[cfg(test)]
mod tests;
