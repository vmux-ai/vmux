use std::result::Result;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_ecs::{
    Operation, OperationCompleted, OperationPlugin, OperationState, OperationTarget, TaskPlugin,
    TaskResult, TaskResultMut, TaskResultOps, TaskSet, TaskToken, TaskTokenOps,
};

#[cfg(host)]
use crate::McpRegistryPlugin;
use crate::state::{
    ToolAdoptRequest, ToolApplyRequest, ToolForgetRequest, ToolImportRequest, ToolInstallRequest,
    ToolLinkRequest, ToolProvider, ToolUninstallRequest, ToolUnlinkRequest, ToolUpdateRequest,
};
use crate::{ToolProviderId, ToolRegistryPlugin, ToolStore, homebrew, npm, state, storage};
#[cfg(host)]
use crate::{apply, io, package, tool_inventory};

pub struct ToolRuntimePlugin;

impl Plugin for ToolRuntimePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<storage::StoragePlugin>() {
            app.add_plugins(storage::StoragePlugin);
        }
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<ToolRegistryPlugin>() {
            app.add_plugins(ToolRegistryPlugin);
        }
        #[cfg(host)]
        app.add_plugins((
            tool_inventory::InventoryPlugin,
            package::PackageChangePlugin,
            apply::ApplyPlugin,
        ));
        #[cfg(host)]
        if !app.is_plugin_added::<McpRegistryPlugin>() {
            app.add_plugins(McpRegistryPlugin);
        }
        #[cfg(host)]
        if !app.is_plugin_added::<io::ObservationIoPlugin>() {
            app.add_plugins(io::ObservationIoPlugin);
        }
        app.add_plugins((
            TaskPlugin::<Result<homebrew::ImportedBrewfile, String>>::default(),
            TaskPlugin::<Result<npm::ImportedNpmManifest, String>>::default(),
        ))
        .configure_sets(
            Update,
            (
                ToolTaskSet::Cancel,
                ToolTaskSet::Start,
                ToolTaskSet::Wake,
                ToolTaskSet::Collect,
                ToolTaskSet::Apply,
            )
                .chain()
                .after(ToolOperationRouteFlush),
        )
        .add_systems(Update, cancel.in_set(ToolTaskSet::Cancel))
        .configure_sets(
            Update,
            ToolOperationCancelSet
                .in_set(ToolTaskSet::Cancel)
                .after(cancel),
        )
        .configure_sets(
            Update,
            (
                TaskSet::of::<Result<homebrew::ImportedBrewfile, String>>(),
                TaskSet::of::<Result<npm::ImportedNpmManifest, String>>(),
            )
                .in_set(ToolTaskSet::Collect),
        )
        .add_observer(accept::<ToolInstallRequest>)
        .add_observer(accept::<ToolUpdateRequest>)
        .add_observer(accept::<ToolUninstallRequest>)
        .add_observer(accept::<ToolForgetRequest>)
        .add_observer(accept::<ToolAdoptRequest>)
        .add_observer(accept::<ToolLinkRequest>)
        .add_observer(accept::<ToolUnlinkRequest>)
        .add_observer(accept::<ToolApplyRequest>)
        .add_observer(accept::<ToolImportRequest>)
        .add_observer(completed)
        .add_observer(store::<homebrew::ImportedBrewfile>)
        .add_observer(store::<npm::ImportedNpmManifest>)
        .add_message::<ToolInventoryChanged>()
        .configure_sets(
            Update,
            (ToolOperationRouteSet, ToolOperationRouteFlush).chain(),
        )
        .add_systems(
            Update,
            bevy_ecs::schedule::ApplyDeferred.in_set(ToolOperationRouteFlush),
        )
        .add_systems(
            Update,
            (
                route_external_operation::<ToolInstallRequest>,
                route_external_operation::<ToolUpdateRequest>,
                route_external_operation::<ToolUninstallRequest>,
                route_external_operation::<ToolForgetRequest>,
                route_external_operation::<ToolAdoptRequest>,
                route_external_operation::<ToolLinkRequest>,
                route_external_operation::<ToolUnlinkRequest>,
                route_external_operation::<ToolApplyRequest>,
                route_external_operation::<ToolImportRequest>,
            )
                .after(ToolOperationRouteFlush),
        )
        .add_systems(
            Update,
            (
                finish_operation::<homebrew::ImportedBrewfile>,
                finish_operation::<npm::ImportedNpmManifest>,
            )
                .in_set(ToolTaskSet::Apply),
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
pub struct ToolOperationRouteSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToolOperationCancelSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, SystemSet)]
struct ToolOperationRouteFlush;

#[derive(Component, Clone)]
pub struct ToolOperationRequest<R: Send + Sync + 'static>(pub R);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalToolOperation;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolStoreOperation;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolOperationFinished;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ToolOperationSucceeded(pub String);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ToolInventoryChanged(pub ToolProvider);

pub type ToolStoreTarget = vmux_ecs::EntityTarget<ToolStore>;
pub type ToolProviderTarget = vmux_ecs::EntityTarget<ToolProviderId>;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct ToolOperationFailed(pub String);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ToolTaskSet {
    Start,
    Cancel,
    Wake,
    Collect,
    Apply,
}

fn cancel(
    mut operations: Query<
        (
            Entity,
            &mut OperationState,
            Option<&TaskToken>,
            Option<&ToolStoreTarget>,
        ),
        With<Operation>,
    >,
    stores: Query<(), With<ToolStore>>,
    mut commands: Commands,
) {
    for (entity, mut state, token, target) in &mut operations {
        let active = matches!(*state, OperationState::Pending | OperationState::Running);
        if active
            && (token.is_some_and(|token| TaskTokenOps(token).is_canceled())
                || target.is_some_and(|target| {
                    !stores.contains(vmux_ecs::EntityTargetOps(*target).entity())
                }))
        {
            *state = OperationState::Canceled;
        }
        if *state == OperationState::Canceled {
            if let Some(token) = token {
                TaskTokenOps(token).cancel();
            }
            commands
                .entity(entity)
                .insert(ToolOperationFinished)
                .remove::<(
                    ToolStoreTarget,
                    ToolProviderTarget,
                    ExternalToolOperation,
                    ToolOperationSucceeded,
                    ToolOperationFailed,
                )>();
        } else if *state == OperationState::Pending
            && token.is_some_and(|token| TaskTokenOps(token).is_active())
        {
            *state = OperationState::Running;
        }
    }
}

fn accept<R: Clone + Send + Sync + 'static>(
    trigger: On<Add<ToolOperationRequest<R>>>,
    requests: Query<(
        &ToolOperationRequest<R>,
        Option<&ToolStoreTarget>,
        Option<&OperationState>,
    )>,
    mut commands: Commands,
) where
    state::ToolOperationKey: From<R>,
{
    let entity = trigger.event_target();
    let Ok((request, target, state)) = requests.get(entity) else {
        return;
    };
    if state
        .is_some_and(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    let operation = state::ToolOperationKey::from(request.0.clone());
    let mut entity = commands.entity(entity);
    entity.insert(Operation::bundle(operation.kind.operation_kind()).unwrap());
    if let Some(target) = target {
        entity.insert(OperationTarget::new(
            vmux_ecs::EntityTargetOps(*target).entity(),
        ));
    }
}

fn completed(
    trigger: On<Add<ToolOperationFinished>>,
    outcomes: Query<(Option<&ToolOperationFailed>, Option<&OperationState>)>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok((failure, state)) = outcomes.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .remove::<(ToolStoreTarget, ToolProviderTarget)>();
    if state == Some(&OperationState::Canceled) {
        commands
            .entity(entity)
            .remove::<(ToolOperationSucceeded, ToolOperationFailed)>();
        return;
    }
    let result = match failure {
        Some(failure) => Err(failure.0.clone()),
        None => Ok(()),
    };
    commands.trigger(OperationCompleted { entity, result });
}

fn finish_operation<T: Component>(
    mut operations: Query<(Entity, &mut TaskResult<Result<T, String>>)>,
    mut commands: Commands,
) {
    for (entity, mut completion) in &mut operations {
        let Some(result) = TaskResultMut(&mut completion).take() else {
            continue;
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => Err(error.to_string()),
        };
        commands.queue(TaskResultOps(&completion).guard(
            entity,
            StoreCompletion {
                entity,
                result: Some(result),
            },
        ));
    }
}

#[derive(Event)]
struct StoreCompletion<T: Component> {
    entity: Entity,
    result: Option<Result<T, String>>,
}

impl<T: Component> Command for StoreCompletion<T> {
    type Out = ();

    fn apply(self, world: &mut World) {
        world.trigger(self);
    }
}

fn store<T: Component>(
    mut receipt: On<StoreCompletion<T>>,
    operations: Query<(
        Option<&OperationState>,
        Option<&vmux_ecs::EntityTarget<ToolStore>>,
    )>,
    stores: Query<(), With<ToolStore>>,
    mut commands: Commands,
) {
    let receipt = receipt.event_mut();
    let Ok((state, target)) = operations.get(receipt.entity) else {
        return;
    };
    if state
        .is_some_and(|state| !matches!(state, OperationState::Pending | OperationState::Running))
    {
        return;
    }
    if target.is_some_and(|target| !stores.contains(vmux_ecs::EntityTargetOps(*target).entity())) {
        commands
            .entity(receipt.entity)
            .insert(OperationState::Canceled);
        return;
    }
    let Some(result) = receipt.result.take() else {
        return;
    };
    match result {
        Ok(output) => {
            commands.entity(receipt.entity).insert(output);
        }
        Err(error) => {
            commands
                .entity(receipt.entity)
                .insert((ToolOperationFinished, ToolOperationFailed(error)));
        }
    }
}

fn route_external_operation<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (Entity, Option<&OperationState>),
        (
            Added<ToolStoreTarget>,
            With<ToolOperationRequest<R>>,
            Without<ToolStoreOperation>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        commands.entity(entity).insert(ExternalToolOperation);
    }
}
