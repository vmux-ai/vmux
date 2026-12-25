use std::collections::HashSet;
use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::*;
use bevy_ecs::world::DeferredWorld;
use tracing::warn;
use vmux_api::JsonSchema;
use vmux_ecs::{CommandSet, DomainSet, JsonArguments, PipelinePlugin};
use vmux_feature::manifest::{self, FeatureId, FeatureManifest};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriteCommandRequests;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WriteCommandBarSnapshots;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReadCommandRequests;

pub struct CommandRuntimePlugin;

impl Plugin for CommandRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PipelinePlugin)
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

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CommandShortcut {
    pub chord: bool,
    pub key: String,
    pub when: Option<String>,
    #[serde(default)]
    pub repeatable: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandMcp {
    pub description: String,
    pub input_schema: JsonSchema,
    pub(super) allow_agent: bool,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct CommandDefinition {
    pub id: String,
    pub aliases: Vec<String>,
    pub label: String,
    pub group: String,
    pub group_message_ids: Vec<String>,
    pub accelerator: Option<String>,
    pub hidden: bool,
    pub native_menu: bool,
    pub shortcut_label: Option<String>,
    pub shortcuts: Vec<CommandShortcut>,
    pub toolbar: Option<CommandToolbar>,
    pub mcp: Option<CommandMcp>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommandToolbar {
    pub icon: vmux_api::BuiltinIcon,
    pub rank: i32,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct CommandInvocation {
    pub caller: Entity,
    pub id: String,
    pub arguments: JsonArguments,
}

#[derive(Component, Clone, Copy, Default)]
pub struct CommandMessage;

#[derive(Component)]
#[require(CommandMessage)]
#[component(on_add = attach_message::<T>)]
pub struct CommandMessageBinding<T: Message + for<'a> TryFrom<&'a CommandInvocation>>(
    PhantomData<fn() -> T>,
);

impl<T: Message + for<'a> TryFrom<&'a CommandInvocation>> CommandMessageBinding<T> {
    pub fn new() -> Self {
        Self(PhantomData)
    }
}

impl<T: Message + for<'a> TryFrom<&'a CommandInvocation>> Default for CommandMessageBinding<T> {
    fn default() -> Self {
        Self::new()
    }
}

fn attach_message<T>(mut world: DeferredWorld, context: HookContext)
where
    T: Message + for<'a> TryFrom<&'a CommandInvocation>,
{
    let entity = context.entity;
    world.commands().entity(entity).observe(forward::<T>);
}

fn forward<T>(trigger: On<CommandDispatch>, mut commands: Commands)
where
    T: Message + for<'a> TryFrom<&'a CommandInvocation>,
{
    let invocation = &trigger.event().invocation;
    let Ok(message) = T::try_from(invocation) else {
        warn!(command = %invocation.id, "command message rejected its registered definition");
        return;
    };
    commands.write_message(message);
}

#[derive(Clone, Copy)]
pub struct CommandBindingRegistration {
    pub(crate) type_id: fn() -> std::any::TypeId,
    pub(crate) feature: vmux_feature::CommandBindingRegistration,
    pub(crate) attach: fn(Entity, &CommandDefinition, &mut Commands),
}

impl CommandBindingRegistration {
    pub const fn of<T, M: 'static>(
        declaration: manifest::FeatureDeclaration<M>,
        selector: Option<&'static str>,
    ) -> Self
    where
        T: Bundle + for<'a> TryFrom<&'a str>,
    {
        Self {
            type_id: std::any::TypeId::of::<T>,
            feature: vmux_feature::CommandBindingRegistration::of(declaration, selector),
            attach: |entity, definition, commands| {
                if let Ok(bundle) = T::try_from(definition.id.as_str()) {
                    commands.entity(entity).insert(bundle);
                }
            },
        }
    }
}

#[derive(Component, Clone, Copy)]
pub(crate) struct RegisteredCommandBinding {
    pub(crate) type_id: std::any::TypeId,
    pub(crate) owner: FeatureId,
    pub(crate) bind: bevy_ecs::system::SystemId<In<(Entity, CommandDefinition)>>,
}

#[derive(Component, Clone, Copy)]
pub(crate) struct RegisteredCommandMessage {
    pub(crate) type_id: std::any::TypeId,
    pub(crate) owner: FeatureId,
    pub(crate) ids: Option<&'static [&'static str]>,
    pub(crate) bind: bevy_ecs::system::SystemId<In<(Entity, CommandDefinition)>>,
}

#[derive(Clone, Copy)]
pub struct CommandMessageRegistration {
    pub(crate) type_id: fn() -> std::any::TypeId,
    pub(crate) owner: fn() -> FeatureId,
    pub(crate) ids: Option<&'static [&'static str]>,
    pub(crate) attach: fn(Entity, &CommandDefinition, &mut Commands),
}

impl CommandMessageRegistration {
    pub const fn of<T, M: 'static>() -> Self
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        Self {
            type_id: std::any::TypeId::of::<T>,
            owner: FeatureId::of::<M>,
            ids: None,
            attach: |entity, definition, commands| {
                let invocation = CommandInvocation::new(Entity::PLACEHOLDER, &definition.id);
                if T::try_from(&invocation).is_ok() {
                    commands
                        .entity(entity)
                        .insert(CommandMessageBinding::<T>::new());
                }
            },
        }
    }

    pub const fn of_ids<T, M: 'static>(ids: &'static [&'static str]) -> Self
    where
        T: Message + for<'a> TryFrom<&'a CommandInvocation>,
    {
        Self {
            type_id: std::any::TypeId::of::<T>,
            owner: FeatureId::of::<M>,
            ids: Some(ids),
            attach: |entity, _, commands| {
                commands
                    .entity(entity)
                    .insert(CommandMessageBinding::<T>::new());
            },
        }
    }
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

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DispatchCommandInvocations;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BindCommands;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct RegisterManifests;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct FlushManifests;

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

#[derive(EntityEvent)]
pub struct CommandDispatch {
    #[event_target]
    pub command: Entity,
    pub invocation: CommandInvocation,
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
            && let Err(error) = mcp.input_schema.validate_value(&invocation.arguments.0)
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
