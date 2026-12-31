use std::mem;

use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    Operation, OperationBundle, OperationCompleted, OperationState, OperationTarget,
    OperationTargetRevision, Revision,
};
use vmux_store::{State, StoreWriteRequest, StoreWriteResult};

use crate::snapshot::Index;

use super::model::{
    CatalogStore, ExtensionSchedule, ExtensionSet, HostPermissions, Icon, Id, InstallOwner,
    Installed, Installing, Loaded, OptionalHostPermissions, OptionalPermissions, PendingInstall,
    Permissions, Popup, ProfileId, PublicKey, Root, Scope, SourceHash, Version, WriteError,
    WriteTaskRequest,
};
use super::{
    CatalogSnapshot, Clock, Grant, Install, Pending, Pin, Queued, RepairRequired, RepairSuspended,
    Save, Toggle, Uninstall, Writing,
};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum AcceptPhase {
    Intake,
    Release,
}

pub(super) struct PipelinePlugin;

impl Plugin for PipelinePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            ExtensionSchedule,
            (AcceptPhase::Intake, AcceptPhase::Release)
                .chain()
                .in_set(ExtensionSet::Accept),
        )
        .add_systems(
            ExtensionSchedule,
            (
                repair.run_if(
                    any_with_component::<RepairRequired>
                        .or_else(any_with_component::<RepairSuspended>),
                ),
                queue.run_if(any_with_component::<Pending>),
                accept.run_if(any_with_component::<Pending>),
            )
                .chain()
                .in_set(AcceptPhase::Intake),
        )
        .add_systems(
            ExtensionSchedule,
            (
                settle.run_if(any_with_component::<PendingInstall>),
                release.run_if(any_with_component::<ReleasedInstall>),
            )
                .chain()
                .in_set(AcceptPhase::Release),
        )
        .add_observer(admit)
        .add_observer(write_autosave)
        .add_observer(discard)
        .add_observer(retire);
    }
}

fn settle(
    operations: Populated<(Entity, &OperationState, &InstallOwner), With<PendingInstall>>,
    mut commands: Commands,
) {
    for (operation, state, owner) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(operation)
            .remove::<(PendingInstall, InstallOwner)>();
        commands.entity(operation).insert(ReleasedInstall(*owner));
    }
}

#[derive(Component)]
pub(super) struct ReleasedInstall(pub(super) InstallOwner);

#[derive(EntityEvent)]
struct Releasing {
    entity: Entity,
}

fn release(released: Populated<Entity, With<ReleasedInstall>>, mut commands: Commands) {
    for entity in &released {
        commands.trigger(Releasing { entity });
    }
}

fn retire(
    event: On<Releasing>,
    released: Query<&ReleasedInstall>,
    entities: Query<(Option<&Installing>, Has<Installed>, Has<Version>)>,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok(released) = released.get(operation) else {
        return;
    };
    let owner = released.0;
    commands.entity(operation).remove::<ReleasedInstall>();
    if let Ok((Some(epoch), installed, _)) = entities.get(owner.association)
        && epoch.0 == operation
    {
        commands.entity(owner.association).remove::<Installing>();
        if !installed {
            commands.entity(owner.association).despawn();
        }
    }
    let Ok((epoch, _, committed)) = entities.get(owner.package) else {
        return;
    };
    let owned = epoch.is_some_and(|epoch| epoch.0 == operation);
    if owned {
        commands.entity(owner.package).remove::<Installing>();
    }
    if !committed && (epoch.is_none() || owned) {
        commands.entity(owner.package).despawn();
    }
}

fn repair(
    roots: Query<
        (
            &Scope,
            &State,
            Has<WriteError>,
            Has<RepairRequired>,
            Has<RepairSuspended>,
        ),
        (With<Loaded>, Without<Writing>),
    >,
    requests: Query<&Scope, With<Pending>>,
    mut commands: Commands,
) {
    for (scope, state, error, repair_required, repair_suspended) in &roots {
        if (!repair_required && !repair_suspended)
            || state.dirty.is_none()
            || (error && !repair_required)
            || requests.iter().any(|request| request.0 == scope.0)
        {
            continue;
        }
        commands.spawn(super::SaveBundle::from(scope.0.clone()));
    }
}

fn write_autosave(
    request: On<StoreWriteRequest<CatalogStore>>,
    roots: Query<(
        &Root,
        &Scope,
        &Revision,
        &State,
        Option<&Loaded>,
        Option<&CatalogSnapshot>,
        Has<Writing>,
        Has<RepairRequired>,
        Has<RepairSuspended>,
    )>,
    mut writes: MessageWriter<WriteTaskRequest>,
    mut commands: Commands,
) {
    let owner = request.entity;
    let Ok((root, scope, base, state, loaded, catalog, writing, repair_required, repair_suspended)) =
        roots.get(owner)
    else {
        commands.trigger(StoreWriteResult::<CatalogStore>::from((
            owner,
            request.revision,
            Err("extension root not found".into()),
        )));
        return;
    };
    if root.0 != scope.0.directory {
        commands.trigger(StoreWriteResult::<CatalogStore>::from((
            owner,
            request.revision,
            Err("extension root not found".into()),
        )));
        return;
    }
    if loaded.is_none() {
        commands.trigger(StoreWriteResult::<CatalogStore>::from((
            owner,
            request.revision,
            Err("extension store is unavailable".into()),
        )));
        return;
    }
    let snapshot = match catalog
        .map(|snap| snap.index.clone())
        .unwrap_or_else(|| Err("extension store is not loaded".into()))
    {
        Ok(snapshot) => snapshot,
        Err(error) => {
            commands.trigger(StoreWriteResult::<CatalogStore>::from((
                owner,
                request.revision,
                Err(error),
            )));
            return;
        }
    };
    if writing || repair_required || repair_suspended {
        commands.trigger(StoreWriteResult::<CatalogStore>::from((
            owner,
            request.revision,
            Err("extension store is busy".into()),
        )));
        return;
    }
    if let Err(error) = <()>::try_from(&snapshot) {
        commands.trigger(StoreWriteResult::<CatalogStore>::from((
            owner,
            request.revision,
            Err(error),
        )));
        return;
    }
    let operation = commands
        .spawn((
            OperationBundle::named("extension.save").running(),
            OperationTarget::new(owner),
            OperationTargetRevision(request.revision),
        ))
        .id();
    commands.entity(owner).insert(Writing {
        ticket: scope.0.clone(),
        operation,
        base: *base,
        revision: request.revision,
        snapshot: snapshot.clone(),
        cleanup: None,
        before: state.clone(),
        managed: true,
    });
    writes.write(WriteTaskRequest {
        ticket: scope.0.clone(),
        operation,
        revision: request.revision,
        snapshot,
    });
}

fn queue(
    requests: Populated<Entity, (With<Pending>, Without<Queued>)>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for entity in &requests {
        let Some(order) = clock.order.checked_add(1) else {
            commands.trigger(OperationCompleted {
                entity,
                result: Err("extension order exhausted".into()),
            });
            commands.entity(entity).remove::<Pending>();
            continue;
        };
        clock.order = order;
        commands.entity(entity).insert(Queued(order));
    }
}

#[derive(EntityEvent)]
pub(super) struct Accepting {
    pub(super) entity: Entity,
}

fn accept(
    requests: Query<(Entity, &Queued, &OperationState), (With<Pending>, With<Operation>)>,
    mut commands: Commands,
) {
    let mut ordered = Vec::new();
    for (entity, queued, state) in &requests {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            ordered.push((queued.0, entity));
        }
    }
    ordered.sort_unstable_by_key(|request| request.0);
    for (_, entity) in ordered {
        commands.trigger(Accepting { entity });
    }
}

#[derive(EntityEvent)]
pub(super) struct Prepared {
    pub(super) entity: Entity,
    pub(super) base: Revision,
    pub(super) before: Index,
    pub(super) result: Result<Index, String>,
}

impl From<(Entity, Revision, String)> for Prepared {
    fn from((entity, base, error): (Entity, Revision, String)) -> Self {
        Self {
            entity,
            base,
            before: Index::default(),
            result: Err(error),
        }
    }
}

fn admit(
    mut event: On<Prepared>,
    requests: Query<
        (
            &Scope,
            &ProfileId,
            &OperationState,
            Option<&Id>,
            Has<Uninstall>,
        ),
        (With<Pending>, With<Queued>),
    >,
    mut roots: Query<(
        &Root,
        &Scope,
        &Revision,
        &mut State,
        Has<Loaded>,
        Has<Writing>,
        Has<RepairRequired>,
        Has<RepairSuspended>,
    )>,
    mut writes: MessageWriter<WriteTaskRequest>,
    mut commands: Commands,
) {
    let event = event.event_mut();
    let operation = event.entity;
    let Ok((scope, profile, status, id, remove)) = requests.get(operation) else {
        return;
    };
    let owner = scope.0.owner;
    if !matches!(status, OperationState::Pending | OperationState::Running) {
        return;
    }
    let Ok((root, root_scope, base, mut state, loaded, writing, repair_required, repair_suspended)) =
        roots.get_mut(owner)
    else {
        return;
    };
    if writing {
        return;
    }
    let proposed = match mem::replace(&mut event.result, Err("extension proposal consumed".into()))
    {
        Ok(proposed) => proposed,
        Err(error) => {
            commands.trigger(OperationCompleted {
                entity: operation,
                result: Err(error),
            });
            commands.entity(operation).remove::<(Pending, Queued)>();
            return;
        }
    };
    let ready = root.0 == scope.0.directory && root_scope.0 == scope.0 && loaded;
    if !ready || *base != event.base {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("extension revision conflict".into()),
        });
        commands.entity(operation).remove::<(Pending, Queued)>();
        return;
    }
    if state.dirty.is_none() && event.before == proposed {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Ok(()),
        });
        commands.entity(operation).remove::<(Pending, Queued)>();
        return;
    }
    if state.phase != vmux_store::Phase::Ready || state.saving.is_some() {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("extension store is busy".into()),
        });
        commands.entity(operation).remove::<(Pending, Queued)>();
        return;
    }
    let before = state.clone();
    let revision = state
        .loaded
        .unwrap_or_default()
        .max(state.dirty.unwrap_or_default())
        .max(state.saving.unwrap_or_default())
        .saturating_add(1);
    state.dirty = None;
    state.saving = Some(revision);
    commands
        .entity(operation)
        .insert((OperationState::Running, OperationTargetRevision(revision)));
    if repair_required || repair_suspended {
        commands
            .entity(owner)
            .remove::<RepairRequired>()
            .insert(RepairSuspended);
    }
    let cleanup = if remove {
        id.map(|id| (id.0.clone(), profile.0.clone()))
    } else {
        None
    };
    commands.entity(owner).insert(Writing {
        ticket: scope.0.clone(),
        operation,
        base: *base,
        revision,
        snapshot: proposed.clone(),
        cleanup,
        before,
        managed: false,
    });
    writes.write(WriteTaskRequest {
        ticket: scope.0.clone(),
        operation,
        revision,
        snapshot: proposed,
    });
}

fn discard(event: On<Remove<Pending>>, mut commands: Commands) {
    commands.entity(event.entity).try_remove::<(
        Scope,
        ProfileId,
        Toggle,
        Pin,
        Uninstall,
        Install,
        Grant,
        Save,
        Id,
    )>();
    commands.entity(event.entity).try_remove::<(
        Name,
        Version,
        Popup,
        Icon,
        Permissions,
        OptionalPermissions,
        HostPermissions,
        OptionalHostPermissions,
        SourceHash,
        PublicKey,
    )>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn despawning_pending_operation_does_not_panic_in_discard_observer() {
        let mut app = App::new();
        app.add_observer(discard);
        let op = app.world_mut().spawn(Pending).id();
        app.world_mut().entity_mut(op).despawn();
        app.update();
        assert!(app.world().get_entity(op).is_err());
    }
}
