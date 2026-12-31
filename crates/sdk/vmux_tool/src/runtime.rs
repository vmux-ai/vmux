use std::result::Result;
use std::sync::atomic::Ordering;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_ecs::system::Commands;
use vmux_ecs::{
    Operation, OperationBundle, OperationCompleted, OperationState, OperationTarget, TaskApply,
    TaskOutcome, TaskPlugin, TaskSet, TaskState, TaskToken, ToolOperationSet,
};

use crate::state::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, LinkRequest,
    McpDraftUpdateRequest, McpRegisterRequest, OpenRequest, Provider, ToolsConfirmExtensionRequest,
    ToolsFilterRequest, ToolsNavigateRequest, ToolsRefreshRequest, ToolsSelectRequest,
    ToolsViewModeRequest, UninstallRequest, UnlinkRequest, UpdateRequest,
};
use crate::{ProviderId, Store, ToolRegistryPlugin, homebrew, npm, state, storage};
use crate::{io, package, tool_inventory};

pub struct ToolRuntimePlugin;

impl Plugin for ToolRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((storage::StoragePlugin, ToolRegistryPlugin));
        app.add_plugins((
            io::ObservationIoPlugin,
            tool_inventory::InventoryPlugin,
            package::PackageChangePlugin,
        ));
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
            (
                ToolOperationSet::Cancel
                    .in_set(ToolTaskSet::Cancel)
                    .after(cancel),
                ToolOperationCancelSet.in_set(ToolOperationSet::Cancel),
            ),
        )
        .configure_sets(
            Update,
            (
                TaskSet::of::<Result<homebrew::ImportedBrewfile, String>>(),
                TaskSet::of::<Result<npm::ImportedNpmManifest, String>>(),
            )
                .in_set(ToolTaskSet::Collect),
        )
        .add_observer(accept::<InstallRequest>)
        .add_observer(accept::<UpdateRequest>)
        .add_observer(accept::<UninstallRequest>)
        .add_observer(accept::<ForgetRequest>)
        .add_observer(accept::<AdoptRequest>)
        .add_observer(accept::<LinkRequest>)
        .add_observer(accept::<UnlinkRequest>)
        .add_observer(accept::<ApplyRequest>)
        .add_observer(accept::<ImportRequest>)
        .add_observer(completed)
        .add_observer(store::<homebrew::ImportedBrewfile>)
        .add_observer(store::<npm::ImportedNpmManifest>)
        .add_message::<InventoryChanged>()
        .add_message::<ToolsRefreshRequest>()
        .add_message::<OpenRequest>()
        .add_message::<ToolsNavigateRequest>()
        .add_message::<ToolsFilterRequest>()
        .add_message::<ToolsViewModeRequest>()
        .add_message::<ToolsSelectRequest>()
        .add_message::<ToolsConfirmExtensionRequest>()
        .add_message::<InstallRequest>()
        .add_message::<UpdateRequest>()
        .add_message::<UninstallRequest>()
        .add_message::<ForgetRequest>()
        .add_message::<AdoptRequest>()
        .add_message::<LinkRequest>()
        .add_message::<UnlinkRequest>()
        .add_message::<ApplyRequest>()
        .add_message::<ImportRequest>()
        .add_message::<McpDraftUpdateRequest>()
        .add_message::<McpRegisterRequest>()
        .configure_sets(
            Update,
            (ToolOperationSet::Route, ToolOperationRouteFlush).chain(),
        )
        .configure_sets(
            Update,
            ToolOperationRouteSet.in_set(ToolOperationSet::Route),
        )
        .add_systems(Update, ApplyDeferred.in_set(ToolOperationRouteFlush))
        .add_systems(
            Update,
            (
                route_external_operation::<InstallRequest>,
                route_external_operation::<UpdateRequest>,
                route_external_operation::<UninstallRequest>,
                route_external_operation::<ForgetRequest>,
                route_external_operation::<AdoptRequest>,
                route_external_operation::<LinkRequest>,
                route_external_operation::<UnlinkRequest>,
                route_external_operation::<ApplyRequest>,
                route_external_operation::<ImportRequest>,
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
pub struct OperationSpec<R: Send + Sync + 'static>(pub R);

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ExternalToolOperation;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreOperation;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OperationFinished;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct OperationSucceeded(pub String);

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct InventoryChanged(pub Provider);

pub type ToolStoreTarget = vmux_ecs::EntityTarget<Store>;
pub type ToolProviderTarget = vmux_ecs::EntityTarget<ProviderId>;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct OperationFailed(pub String);

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolTaskSet {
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
    stores: Query<(), With<Store>>,
    mut commands: Commands,
) {
    for (entity, mut state, token, target) in &mut operations {
        let active = matches!(*state, OperationState::Pending | OperationState::Running);
        if active
            && (token
                .is_some_and(|token| token.state.load(Ordering::Acquire) == TaskState::CANCELED)
                || target.is_some_and(|target| {
                    !stores.contains(vmux_ecs::EntityTargetOps(*target).entity())
                }))
        {
            *state = OperationState::Canceled;
        }
        if *state == OperationState::Canceled {
            if let Some(token) = token {
                let _ = token.state.compare_exchange(
                    TaskState::ACTIVE,
                    TaskState::CANCELED,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
            commands.entity(entity).insert(OperationFinished).remove::<(
                ToolStoreTarget,
                ToolProviderTarget,
                ExternalToolOperation,
                OperationSucceeded,
                OperationFailed,
            )>();
        } else if *state == OperationState::Pending
            && token.is_some_and(|token| token.state.load(Ordering::Acquire) == TaskState::ACTIVE)
        {
            *state = OperationState::Running;
        }
    }
}

fn accept<R: Clone + Send + Sync + 'static>(
    trigger: On<Add<OperationSpec<R>>>,
    requests: Query<(
        &OperationSpec<R>,
        Option<&ToolStoreTarget>,
        Option<&OperationState>,
    )>,
    mut commands: Commands,
) where
    state::OperationKey: From<R>,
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
    let operation = state::OperationKey::from(request.0.clone());
    let mut entity = commands.entity(entity);
    entity.insert(OperationBundle::named(<&'static str>::from(operation.kind)));
    if let Some(target) = target {
        entity.insert(OperationTarget::new(
            vmux_ecs::EntityTargetOps(*target).entity(),
        ));
    }
}

fn completed(
    trigger: On<Add<OperationFinished>>,
    outcomes: Query<(Option<&OperationFailed>, Option<&OperationState>)>,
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
            .remove::<(OperationSucceeded, OperationFailed)>();
        return;
    }
    let result = match failure {
        Some(failure) => Err(failure.0.clone()),
        None => Ok(()),
    };
    commands.trigger(OperationCompleted { entity, result });
}

fn finish_operation<T: Component>(
    mut operations: Query<(Entity, &mut TaskOutcome<Result<T, String>>)>,
    mut commands: Commands,
) {
    for (entity, mut completion) in &mut operations {
        let Some(result) = completion.value.take() else {
            continue;
        };
        let result = match result {
            Ok(result) => result,
            Err(error) => Err(error.to_string()),
        };
        commands.queue(TaskApply::from((
            entity,
            &*completion,
            StoreCompletion {
                entity,
                result: Some(result),
            },
        )));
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
        Option<&vmux_ecs::EntityTarget<Store>>,
    )>,
    stores: Query<(), With<Store>>,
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
                .insert((OperationFinished, OperationFailed(error)));
        }
    }
}

fn route_external_operation<R: Clone + Send + Sync + 'static>(
    requests: Query<
        (Entity, Option<&OperationState>),
        (
            Added<ToolStoreTarget>,
            With<OperationSpec<R>>,
            Without<StoreOperation>,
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
