use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, PageMetadata, UiEvent};

use crate::presentation::{Context as ToolOperationContext, State as ToolPageState};
use crate::route::ToolRoute;
use vmux_tool::state::{
    AdoptRequest, ApplyRequest, ForgetRequest, ImportRequest, InstallRequest, LinkRequest,
    OperationKey, OperationNotice, UninstallRequest, UnlinkRequest, UpdateRequest,
};
use vmux_tool::tool_inventory::{
    PendingToolOperation, Registry as ToolRegistry, Scan, Sequence as OperationRequestSequence,
};
use vmux_tool::{
    ExternalToolOperation, InventoryChanged, OperationFailed, OperationFinished, OperationSpec,
    OperationSucceeded, ProviderBinding, ProviderId, Store, ToolOperationCancelSet,
    ToolProviderTarget, ToolStoreTarget,
};

use super::DrainSet;

pub(super) struct OperationHostPlugin;

impl Plugin for OperationHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request::<InstallRequest>)
            .add_observer(request::<UpdateRequest>)
            .add_observer(request::<UninstallRequest>)
            .add_observer(request::<ForgetRequest>)
            .add_observer(request::<AdoptRequest>)
            .add_observer(request::<LinkRequest>)
            .add_observer(request::<UnlinkRequest>)
            .add_observer(request::<ApplyRequest>)
            .add_observer(request::<ImportRequest>)
            .add_systems(Update, cancel.in_set(ToolOperationCancelSet))
            .add_systems(
                Update,
                (
                    refuse_unsupported::<InstallRequest>,
                    refuse_unsupported::<UpdateRequest>,
                    refuse_unsupported::<UninstallRequest>,
                    refuse_unsupported::<ForgetRequest>,
                    refuse_unsupported::<AdoptRequest>,
                    refuse_unsupported::<LinkRequest>,
                    refuse_unsupported::<UnlinkRequest>,
                    refuse_unsupported::<ApplyRequest>,
                    refuse_unsupported::<ImportRequest>,
                )
                    .in_set(DrainSet::Refuse),
            )
            .add_systems(
                Update,
                (drain_succeeded, drain_failed, drain_canceled)
                    .chain()
                    .in_set(DrainSet::Operations),
            )
            .add_systems(PostUpdate, start.after(vmux_job::JobSet::Cleanup));
    }
}

fn request<R>(
    trigger: On<UiEvent<R>>,
    mut registries: Query<(Entity, &Store, &mut OperationRequestSequence), With<ToolRegistry>>,
    mut states: Query<&mut ToolPageState>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) where
    R: Clone + Send + Sync + 'static,
    OperationKey: From<R>,
{
    let target = trigger.event_target();
    let Ok(metadata) = metadata.get(target) else {
        return;
    };
    let Ok(route) = ToolRoute::try_from(metadata.url.as_str()) else {
        return;
    };
    let Ok((registry, store, mut sequence)) = registries.single_mut() else {
        return;
    };
    let request = trigger.event().payload.clone();
    let operation = OperationKey::from(request.clone());
    let operation_id = sequence.0;
    sequence.0 = sequence.0.wrapping_add(1);
    let generation = match states.get_mut(target) {
        Ok(mut page) => {
            if !page
                .source
                .as_ref()
                .is_some_and(|(source, captured)| *source == registry && captured == store)
            {
                page.source = Some((registry, store.clone()));
                page.generation = operation_id;
            }
            if page.route != route.as_ref() {
                page.route = route.as_ref().to_string();
                page.selected = None;
                page.confirm_extension = None;
            }
            page.notice = None;
            page.revision = page.revision.wrapping_add(1).max(1);
            page.generation
        }
        Err(_) => {
            let mut page = ToolPageState::from(operation_id);
            page.source = Some((registry, store.clone()));
            page.route = route.as_ref().to_string();
            page.revision = page.revision.wrapping_add(1).max(1);
            commands.entity(target).insert(page);
            operation_id
        }
    };
    commands.spawn((
        PendingToolOperation,
        ToolOperationContext {
            operation_id,
            target,
            generation,
            operation,
            registry,
            store: store.clone(),
        },
        OperationSpec(request),
    ));
}

fn cancel(
    operations: Query<(Entity, &ToolOperationContext, &OperationState)>,
    stores: Query<&Store, With<ToolRegistry>>,
    mut commands: Commands,
) {
    for (entity, context, state) in &operations {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        if stores.get(context.registry).ok() != Some(&context.store) {
            commands.entity(entity).insert(OperationState::Canceled);
        }
    }
}

fn start(
    pending: Populated<
        (Entity, &ToolOperationContext, &OperationState),
        (With<PendingToolOperation>, Without<OperationFinished>),
    >,
    active: Query<&OperationState, With<EntityTarget<Store>>>,
    scans: Query<(), With<Scan>>,
    stores: Query<&Store, With<ToolRegistry>>,
    providers: Query<(Entity, &ProviderId), With<ProviderBinding>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    if active
        .iter()
        .any(|state| matches!(state, OperationState::Pending | OperationState::Running))
        || !scans.is_empty()
    {
        return;
    }
    let mut next = None;
    for (entity, operation, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        match next {
            Some((_, operation_id, _)) if operation_id <= operation.operation_id => {}
            _ => next = Some((entity, operation.operation_id, operation)),
        }
    }
    let Some((entity, _, context)) = next else {
        return;
    };
    let Ok(storage) = stores.get(context.registry) else {
        return;
    };
    if storage != &context.store || storage.execution.is_busy() {
        return;
    }
    let mut operation_entity = commands.entity(entity);
    operation_entity
        .remove::<PendingToolOperation>()
        .insert(ToolStoreTarget::new(context.registry));
    if let Some((provider, _)) = providers
        .iter()
        .find(|(_, provider)| provider.0 == context.operation.provider)
    {
        operation_entity.insert(ToolProviderTarget::new(provider));
    }
    if let Some(wake) = &wake {
        wake.0.wake_by_ref();
    }
}

fn refuse_unsupported<R: Clone + Send + Sync + 'static>(
    operations: Populated<
        (
            Entity,
            &OperationSpec<R>,
            &ToolStoreTarget,
            Option<&OperationState>,
        ),
        (With<ExternalToolOperation>, Without<OperationFinished>),
    >,
    stores: Query<(), With<Store>>,
    mut commands: Commands,
) where
    OperationKey: From<R>,
{
    for (entity, request, target, state) in &operations {
        if !state
            .is_some_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        let operation = OperationKey::from(request.0.clone());
        let message = if stores.contains(vmux_ecs::EntityTargetOps(*target).entity()) {
            format!(
                "{} does not support this operation",
                operation.provider.id()
            )
        } else {
            "tool store entity is unavailable".to_string()
        };
        commands
            .entity(entity)
            .remove::<ExternalToolOperation>()
            .insert((OperationFinished, OperationFailed(message)));
    }
}

fn drain_succeeded(
    operations: Populated<
        (
            Entity,
            &ToolOperationContext,
            &OperationSucceeded,
            Has<vmux_tool::ToolPackagePublished>,
        ),
        With<OperationFinished>,
    >,
    mut registry: Single<(Entity, &Store, &mut ToolRegistry)>,
    mut states: Query<&mut ToolPageState>,
    mut changed: MessageWriter<InventoryChanged>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let (registry, store, ref mut state) = *registry;
    for (entity, operation, completion, published) in &operations {
        if let Ok(mut page) = states.get_mut(operation.target)
            && page.generation == operation.generation
            && page.source.as_ref().is_some_and(|(source, captured)| {
                *source == operation.registry && captured == &operation.store
            })
        {
            page.notice = Some(OperationNotice {
                operation: operation.operation.clone(),
                success: true,
                message: completion.0.clone(),
            });
            page.revision = page.revision.wrapping_add(1).max(1);
        }
        if !published && operation.registry == registry && &operation.store == store {
            state.dirty = true;
            state.generation = state.generation.wrapping_add(1);
            changed.write(InventoryChanged(operation.operation.provider.clone()));
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(entity).remove::<ToolOperationContext>();
    }
}

fn drain_failed(
    operations: Query<(Entity, &ToolOperationContext, &OperationFailed), With<OperationFinished>>,
    mut states: Query<&mut ToolPageState>,
    mut commands: Commands,
) {
    for (entity, operation, failure) in &operations {
        if let Ok(mut page) = states.get_mut(operation.target)
            && page.generation == operation.generation
            && page.source.as_ref().is_some_and(|(source, captured)| {
                *source == operation.registry && captured == &operation.store
            })
        {
            page.notice = Some(OperationNotice {
                operation: operation.operation.clone(),
                success: false,
                message: failure.0.clone(),
            });
            page.revision = page.revision.wrapping_add(1).max(1);
        }
        commands.entity(entity).remove::<ToolOperationContext>();
    }
}

fn drain_canceled(
    operations: Query<(Entity, &ToolOperationContext, &OperationState)>,
    mut states: Query<&mut ToolPageState>,
    mut commands: Commands,
) {
    for (entity, operation, state) in &operations {
        if *state != OperationState::Canceled {
            continue;
        }
        if let Ok(mut page) = states.get_mut(operation.target)
            && page.generation == operation.generation
            && page.source.as_ref().is_some_and(|(source, captured)| {
                *source == operation.registry && captured == &operation.store
            })
        {
            page.revision = page.revision.wrapping_add(1).max(1);
        }
        commands
            .entity(entity)
            .remove::<(ToolOperationContext, PendingToolOperation)>();
    }
}
