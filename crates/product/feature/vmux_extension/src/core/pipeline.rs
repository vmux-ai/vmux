use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::store::{State, StoreWriteRequest, StoreWriteResult};
use vmux_ecs::{
    Operation, OperationBundle, OperationCompleted, OperationState, OperationTarget,
    OperationTargetRevision, Revision,
};

use crate::snapshot::Index;

use super::model::{
    Association, CatalogStore, ExtensionSchedule, ExtensionSet, HostPermissions, Icon, Id,
    InstallOwner, InstallRequest, Installed, Installing, Loaded, OptionalHostPermissions,
    OptionalPermissions, Permissions, Popup, ProfileId, PublicKey, Scope, SourceHash, Ticket,
    Version, WriteError, WriteTaskRequest,
};
use super::{
    Catalog, Clock, Grant, Install, Pending, Pin, Queued, RepairRequired, RepairSuspended, Save,
    Toggle, Uninstall, Writing,
};

pub(super) struct PipelinePlugin;

impl Plugin for PipelinePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            ExtensionSchedule,
            (
                repair.run_if(
                    any_with_component::<RepairRequired>
                        .or_else(any_with_component::<RepairSuspended>),
                ),
                queue.run_if(any_with_component::<Pending>),
                accept.run_if(any_with_component::<Pending>),
                settle.run_if(any_with_component::<InstallRequest>),
                release.run_if(any_with_component::<ReleasedInstall>),
            )
                .chain()
                .in_set(ExtensionSet::Accept),
        )
        .add_observer(admit)
        .add_observer(write_autosave)
        .add_observer(discard)
        .add_observer(retire);
    }
}

fn settle(
    operations: Query<(Entity, &OperationState, &InstallOwner), With<InstallRequest>>,
    mut commands: Commands,
) {
    for (operation, state, owner) in &operations {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(operation)
            .remove::<(InstallRequest, InstallOwner)>();
        commands.entity(operation).insert(ReleasedInstall(*owner));
    }
}

#[derive(Component)]
pub(super) struct ReleasedInstall(pub(super) InstallOwner);

#[derive(EntityEvent)]
struct Releasing {
    entity: Entity,
}

fn release(released: Query<Entity, With<ReleasedInstall>>, mut commands: Commands) {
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
    mut store: ParamSet<(
        Catalog,
        Query<
            (
                &Scope,
                &Revision,
                &State,
                Has<Writing>,
                Has<RepairRequired>,
                Has<RepairSuspended>,
            ),
            With<Loaded>,
        >,
    )>,
    mut writes: MessageWriter<WriteTaskRequest>,
    mut commands: Commands,
) {
    let owner = request.entity;
    let snapshot = {
        let catalog = store.p0();
        let Some(ticket) = catalog.ticket(owner).cloned() else {
            commands.trigger(StoreWriteResult::<CatalogStore>::err(
                owner,
                request.revision,
                "extension root not found",
            ));
            return;
        };
        if !catalog.ready(&ticket) {
            commands.trigger(StoreWriteResult::<CatalogStore>::err(
                owner,
                request.revision,
                "extension store is unavailable",
            ));
            return;
        }
        match catalog.snapshot(owner) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                commands.trigger(StoreWriteResult::<CatalogStore>::err(
                    owner,
                    request.revision,
                    error,
                ));
                return;
            }
        }
    };
    let roots = store.p1();
    let Ok((scope, base, state, writing, repair_required, repair_suspended)) = roots.get(owner)
    else {
        commands.trigger(StoreWriteResult::<CatalogStore>::err(
            owner,
            request.revision,
            "extension root is not loaded",
        ));
        return;
    };
    if writing || repair_required || repair_suspended {
        commands.trigger(StoreWriteResult::<CatalogStore>::err(
            owner,
            request.revision,
            "extension store is busy",
        ));
        return;
    }
    if let Err(error) = snapshot.validate() {
        commands.trigger(StoreWriteResult::<CatalogStore>::err(
            owner,
            request.revision,
            error,
        ));
        return;
    }
    let operation = commands
        .spawn((
            OperationBundle::try_new("extension.save")
                .unwrap()
                .running(),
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
    requests: Query<Entity, (With<Pending>, Without<Queued>)>,
    mut clock: ResMut<Clock>,
    mut commands: Commands,
) {
    for entity in &requests {
        clock.order = clock
            .order
            .checked_add(1)
            .expect("extension order exhausted");
        commands.entity(entity).insert(Queued(clock.order));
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

#[derive(SystemParam)]
struct Admission<'w, 's> {
    writing: Query<'w, 's, (), With<Writing>>,
    store: ParamSet<
        'w,
        's,
        (
            Catalog<'w, 's>,
            Query<
                'w,
                's,
                (
                    &'static Revision,
                    &'static mut State,
                    Has<RepairRequired>,
                    Has<RepairSuspended>,
                ),
            >,
        ),
    >,
}

#[derive(SystemParam)]
pub(super) struct Provisional<'w, 's> {
    pub(super) packages: Query<'w, 's, (&'static Id, &'static ChildOf)>,
    pub(super) associations: Query<
        'w,
        's,
        (Entity, &'static ProfileId, &'static ChildOf),
        (With<Association>, Without<Installed>),
    >,
}

#[derive(SystemParam)]
pub(super) struct Proposals<'w, 's> {
    requests: Query<
        'w,
        's,
        (&'static Scope, &'static ProfileId, &'static OperationState),
        (With<Pending>, With<Queued>),
    >,
    writing: Query<'w, 's, (), With<Writing>>,
    catalog: Catalog<'w, 's>,
}

impl Proposals<'_, '_> {
    pub(super) fn read(
        &self,
        operation: Entity,
    ) -> Option<(Ticket, String, Revision, Result<Index, String>)> {
        let (scope, profile, state) = self.requests.get(operation).ok()?;
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || self.writing.contains(scope.0.owner)
        {
            return None;
        }
        let result = if self.catalog.ready(&scope.0) {
            self.catalog.snapshot(scope.0.owner)
        } else {
            Err("extension store is unavailable".into())
        };
        Some((
            scope.0.clone(),
            profile.0.clone(),
            self.catalog.revision(scope.0.owner).unwrap_or_default(),
            result,
        ))
    }
}

#[derive(EntityEvent)]
pub(super) struct Prepared {
    pub(super) entity: Entity,
    pub(super) base: Revision,
    pub(super) before: Index,
    pub(super) result: Result<Index, String>,
}

impl Prepared {
    pub(super) fn rejected(entity: Entity, base: Revision, error: String) -> Self {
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
    mut admission: Admission,
    mut writes: MessageWriter<WriteTaskRequest>,
    mut commands: Commands,
) {
    let event = event.event_mut();
    let operation = event.entity;
    let Ok((scope, profile, status, id, remove)) = requests.get(operation) else {
        return;
    };
    let owner = scope.0.owner;
    if !matches!(status, OperationState::Pending | OperationState::Running)
        || admission.writing.contains(owner)
    {
        return;
    }
    let proposed =
        match std::mem::replace(&mut event.result, Err("extension proposal consumed".into())) {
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
    let catalog = admission.store.p0();
    if !catalog.ready(&scope.0) || catalog.revision(owner) != Some(event.base) {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("extension revision conflict".into()),
        });
        commands.entity(operation).remove::<(Pending, Queued)>();
        return;
    }
    let mut states = admission.store.p1();
    let (base, mut state, repair_required, repair_suspended) = states.get_mut(owner).unwrap();
    if state.dirty.is_none() && event.before == proposed {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Ok(()),
        });
        commands.entity(operation).remove::<(Pending, Queued)>();
        return;
    }
    let before = state.clone();
    let revision = state
        .loaded
        .unwrap_or_default()
        .max(state.dirty.unwrap_or_default())
        .max(state.saving.unwrap_or_default());
    state.dirty = Some(revision.saturating_add(1));
    let revision = if state.phase == vmux_ecs::store::Phase::Ready && state.saving.is_none() {
        let revision = state.dirty.take();
        state.saving = revision;
        revision
    } else {
        None
    }
    .unwrap();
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
