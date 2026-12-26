use bevy::prelude::*;
use vmux_ecs::{EntityTarget, OperationState, PageMetadata, UiEvent};

use crate::presentation::{Context as ToolOperationContext, State as ToolPageState};
use vmux_tool::state::{
    ToolAdoptRequest, ToolApplyRequest, ToolForgetRequest, ToolImportRequest, ToolInstallRequest,
    ToolLinkRequest, ToolOperationKey, ToolOperationNotice, ToolUninstallRequest,
    ToolUnlinkRequest, ToolUpdateRequest,
};
use vmux_tool::tool_inventory::{
    PendingToolOperation, Registry as ToolRegistry, Scan, Sequence as OperationRequestSequence,
};
use vmux_tool::{
    ExternalToolOperation, ToolInventoryChanged, ToolOperationCancelSet, ToolOperationFailed,
    ToolOperationFinished, ToolOperationRequest, ToolOperationSucceeded, ToolProviderBinding,
    ToolProviderId, ToolProviderTarget, ToolStore, ToolStoreTarget,
};

use super::DrainSet;

pub(super) struct OperationHostPlugin;

impl Plugin for OperationHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(request::<ToolInstallRequest>)
            .add_observer(request::<ToolUpdateRequest>)
            .add_observer(request::<ToolUninstallRequest>)
            .add_observer(request::<ToolForgetRequest>)
            .add_observer(request::<ToolAdoptRequest>)
            .add_observer(request::<ToolLinkRequest>)
            .add_observer(request::<ToolUnlinkRequest>)
            .add_observer(request::<ToolApplyRequest>)
            .add_observer(request::<ToolImportRequest>)
            .add_systems(Update, cancel.in_set(ToolOperationCancelSet))
            .add_systems(
                Update,
                (
                    refuse_unsupported::<ToolInstallRequest>,
                    refuse_unsupported::<ToolUpdateRequest>,
                    refuse_unsupported::<ToolUninstallRequest>,
                    refuse_unsupported::<ToolForgetRequest>,
                    refuse_unsupported::<ToolAdoptRequest>,
                    refuse_unsupported::<ToolLinkRequest>,
                    refuse_unsupported::<ToolUnlinkRequest>,
                    refuse_unsupported::<ToolApplyRequest>,
                    refuse_unsupported::<ToolImportRequest>,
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
    mut registries: Query<(Entity, &ToolStore, &mut OperationRequestSequence), With<ToolRegistry>>,
    mut states: Query<&mut ToolPageState>,
    metadata: Query<&PageMetadata>,
    mut commands: Commands,
) where
    R: Clone + Send + Sync + 'static,
    ToolOperationKey: From<R>,
{
    let target = trigger.event_target();
    let Ok(metadata) = metadata.get(target) else {
        return;
    };
    let Some(route) = crate::route::ToolRoute::parse(&metadata.url) else {
        return;
    };
    let Ok((registry, store, mut sequence)) = registries.single_mut() else {
        return;
    };
    let request = trigger.event().payload.clone();
    let operation = ToolOperationKey::from(request.clone());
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
            if page.route != route.id() {
                page.route = route.id().to_string();
                page.selected = None;
                page.confirm_extension = None;
            }
            page.notice = None;
            page.revision = page.revision.wrapping_add(1).max(1);
            page.generation
        }
        Err(_) => {
            let mut page = ToolPageState::new(operation_id);
            page.source = Some((registry, store.clone()));
            page.route = route.id().to_string();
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
        ToolOperationRequest(request),
    ));
}

fn cancel(
    operations: Query<(Entity, &ToolOperationContext, &OperationState)>,
    stores: Query<&ToolStore, With<ToolRegistry>>,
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
    pending: Query<
        (Entity, &ToolOperationContext, &OperationState),
        (With<PendingToolOperation>, Without<ToolOperationFinished>),
    >,
    active: Query<&OperationState, With<EntityTarget<ToolStore>>>,
    scans: Query<(), With<Scan>>,
    stores: Query<&ToolStore, With<ToolRegistry>>,
    providers: Query<(Entity, &ToolProviderId), With<ToolProviderBinding>>,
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
    operations: Query<
        (
            Entity,
            &ToolOperationRequest<R>,
            &ToolStoreTarget,
            Option<&OperationState>,
        ),
        (With<ExternalToolOperation>, Without<ToolOperationFinished>),
    >,
    stores: Query<(), With<ToolStore>>,
    mut commands: Commands,
) where
    ToolOperationKey: From<R>,
{
    for (entity, request, target, state) in &operations {
        if !state
            .is_some_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        let operation = ToolOperationKey::from(request.0.clone());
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
            .insert((ToolOperationFinished, ToolOperationFailed(message)));
    }
}

fn drain_succeeded(
    operations: Query<
        (
            Entity,
            &ToolOperationContext,
            &ToolOperationSucceeded,
            Has<vmux_tool::ToolPackagePublished>,
        ),
        With<ToolOperationFinished>,
    >,
    mut registry: Query<(Entity, &ToolStore, &mut ToolRegistry)>,
    mut states: Query<&mut ToolPageState>,
    mut changed: MessageWriter<ToolInventoryChanged>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let Ok((registry, store, mut state)) = registry.single_mut() else {
        return;
    };
    for (entity, operation, completion, published) in &operations {
        if let Ok(mut page) = states.get_mut(operation.target)
            && page.generation == operation.generation
            && page.source.as_ref().is_some_and(|(source, captured)| {
                *source == operation.registry && captured == &operation.store
            })
        {
            page.notice = Some(ToolOperationNotice {
                operation: operation.operation.clone(),
                success: true,
                message: completion.0.clone(),
            });
            page.revision = page.revision.wrapping_add(1).max(1);
        }
        if !published && operation.registry == registry && &operation.store == store {
            state.dirty = true;
            state.generation = state.generation.wrapping_add(1);
            changed.write(ToolInventoryChanged(operation.operation.provider.clone()));
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
        }
        commands.entity(entity).remove::<ToolOperationContext>();
    }
}

fn drain_failed(
    operations: Query<
        (Entity, &ToolOperationContext, &ToolOperationFailed),
        With<ToolOperationFinished>,
    >,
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
            page.notice = Some(ToolOperationNotice {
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
