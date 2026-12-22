use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::store::{State, StoreWriteResult};
use vmux_ecs::{Operation, OperationCompleted, OperationState, Revision};

use crate::snapshot::ExtensionGrants;

use super::model::{
    Association, CatalogStore, Changed, CleanupRequest, Enabled, ExtensionSchedule, ExtensionSet,
    Grants, HostPermissions, Id, InstallOwner, InstallRequest, Installing, LoadCompleted,
    LoadRequest, Loaded, OptionalHostPermissions, OptionalPermissions, Package, Permissions,
    PreparedEvidence, ProfileId, Root, Scope, Seed, SourceHash, Ticket, WriteCompleted, WriteError,
};
use super::pipeline::ReleasedInstall;
use super::reconcile::Reconciler;
use super::{Clock, Pending, Queued, Reconcile, RepairRequired, RepairSuspended, Writing};

pub(super) struct ResolvePlugin;

impl Plugin for ResolvePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            ExtensionSchedule,
            (reset, begin, cancel, restore, finish, reconcile, evidence)
                .chain()
                .in_set(ExtensionSet::Resolve),
        )
        .add_observer(start);
    }
}

fn reset(
    roots: Query<(
        Entity,
        Ref<Root>,
        Option<&Scope>,
        Option<&Seed>,
        Option<&Writing>,
        Has<RepairRequired>,
        Has<RepairSuspended>,
    )>,
    packages: Query<(Entity, &ChildOf), With<Package>>,
    mut clock: ResMut<Clock>,
    mut loads: MessageWriter<LoadRequest>,
    mut completed: MessageWriter<LoadCompleted>,
    mut commands: Commands,
) {
    for (owner, root, scope, seed, writing, repair_required, repair_suspended) in &roots {
        if seed.is_none()
            && !root.is_changed()
            && scope.is_some_and(|scope| scope.0.directory == root.0)
        {
            continue;
        }
        for (entity, parent) in &packages {
            if parent.parent() == owner {
                commands.entity(entity).despawn();
            }
        }
        clock.generation = clock
            .generation
            .checked_add(1)
            .expect("extension generation exhausted");
        let ticket = Ticket {
            owner,
            directory: root.0.clone(),
            generation: clock.generation,
        };
        let mut state = State::default();
        state.phase = vmux_ecs::store::Phase::Materialize;
        let repair = writing.is_some() || repair_required || repair_suspended;
        if repair {
            let revision = state
                .loaded
                .unwrap_or_default()
                .max(state.dirty.unwrap_or_default())
                .max(state.saving.unwrap_or_default());
            state.dirty = Some(revision.saturating_add(1));
        }
        commands
            .entity(owner)
            .remove::<(
                Loaded,
                Writing,
                WriteError,
                Seed,
                RepairRequired,
                RepairSuspended,
            )>()
            .insert((Scope(ticket.clone()), state, Revision::default()));
        if repair {
            commands.entity(owner).insert(RepairRequired);
        }
        if let Some(seed) = seed {
            completed.write(LoadCompleted {
                ticket,
                result: seed.0.clone(),
            });
        } else {
            loads.write(LoadRequest(ticket));
        }
    }
}

#[derive(EntityEvent)]
struct Starting {
    entity: Entity,
}

fn begin(
    requests: Query<
        (Entity, &OperationState),
        (With<Operation>, With<InstallRequest>, Without<InstallOwner>),
    >,
    mut commands: Commands,
) {
    for (entity, state) in &requests {
        if matches!(state, OperationState::Pending | OperationState::Running) {
            commands.trigger(Starting { entity });
        }
    }
}

fn start(
    event: On<Starting>,
    requests: Query<(&InstallRequest, &OperationState), (With<Operation>, Without<InstallOwner>)>,
    roots: Query<(&Root, &Scope, Has<Loaded>)>,
    packages: Query<(Entity, &Id, &ChildOf), With<Package>>,
    associations: Query<(Entity, &ProfileId, &ChildOf), With<Association>>,
    mut commands: Commands,
) {
    let operation = event.entity;
    let Ok((request, state)) = requests.get(operation) else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running) {
        return;
    }
    let root = request.ticket.owner;
    if !roots.get(root).is_ok_and(|(root, scope, loaded)| {
        root.0 == request.ticket.directory && scope.0 == request.ticket && loaded
    }) || request.id.len() != 32
        || !request.id.bytes().all(|byte| (b'a'..=b'p').contains(&byte))
    {
        commands.trigger(OperationCompleted {
            entity: operation,
            result: Err("invalid extension installation context".into()),
        });
        commands.entity(operation).remove::<InstallRequest>();
        return;
    }
    let mut found = None;
    for (entity, id, parent) in &packages {
        if parent.parent() == root && id.0 == request.id {
            found = Some(entity);
            break;
        }
    }
    let package = match found {
        Some(entity) => entity,
        None => commands
            .spawn((Package, Id(request.id.clone()), ChildOf(root)))
            .id(),
    };
    let mut found = None;
    for (entity, profile, parent) in &associations {
        if parent.parent() == package && profile.0 == request.profile {
            found = Some(entity);
            break;
        }
    }
    let association = match found {
        Some(entity) => entity,
        None => commands
            .spawn((
                Association,
                ProfileId(request.profile.clone()),
                Grants::default(),
                ChildOf(package),
            ))
            .id(),
    };
    commands.entity(package).insert(Installing(operation));
    commands.entity(association).insert(Installing(operation));
    commands.entity(operation).insert(InstallOwner {
        package,
        association,
    });
}

fn cancel(
    mut operations: Query<
        (
            Entity,
            Option<&Scope>,
            Option<&InstallRequest>,
            Option<&InstallOwner>,
            &mut OperationState,
        ),
        (With<Operation>, Or<(With<Pending>, With<InstallRequest>)>),
    >,
    roots: Query<(&Root, &Scope)>,
    installing: Query<&Installing>,
    mut commands: Commands,
) {
    for (operation, request, install, owner, mut state) in &mut operations {
        let ticket = match (request, install) {
            (Some(scope), _) => &scope.0,
            (_, Some(install)) => &install.ticket,
            _ => continue,
        };
        let current = roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.directory && scope.0 == *ticket);
        let owned = owner.is_none_or(|owner| {
            installing
                .get(owner.package)
                .is_ok_and(|epoch| epoch.0 == operation)
                && installing
                    .get(owner.association)
                    .is_ok_and(|epoch| epoch.0 == operation)
        });
        if current && owned {
            continue;
        }
        if matches!(*state, OperationState::Pending | OperationState::Running) {
            *state = OperationState::Canceled;
        }
        commands
            .entity(operation)
            .remove::<(Pending, Queued, InstallRequest, InstallOwner)>();
        if let Some(owner) = owner {
            commands.entity(operation).insert(ReleasedInstall(*owner));
        }
    }
}

fn restore(
    mut completed: MessageReader<LoadCompleted>,
    mut roots: Query<(&Root, &Scope, &mut State, Has<Loaded>)>,
    mut updates: MessageWriter<Reconcile>,
    mut commands: Commands,
) {
    for completion in completed.read() {
        let ticket = &completion.ticket;
        let Ok((root, scope, mut state, loaded)) = roots.get_mut(ticket.owner) else {
            continue;
        };
        if loaded || root.0 != ticket.directory || scope.0 != *ticket {
            continue;
        }
        let snapshot = match &completion.result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                {
                    state.phase = vmux_ecs::store::Phase::Failed;
                    state.error = Some(error.clone());
                }
                continue;
            }
        };
        if let Err(error) = snapshot.validate() {
            {
                state.phase = vmux_ecs::store::Phase::Failed;
                state.error = Some(error);
            }
            continue;
        }
        state.phase = vmux_ecs::store::Phase::Ready;
        if snapshot.requires_save() {
            let revision = state
                .loaded
                .unwrap_or_default()
                .max(state.dirty.unwrap_or_default())
                .max(state.saving.unwrap_or_default());
            state.dirty = Some(revision.saturating_add(1));
        }
        commands.entity(ticket.owner).insert(Loaded);
        updates.write(Reconcile {
            ticket: ticket.clone(),
            snapshot: snapshot.clone(),
            revision: Revision::default(),
        });
    }
}

#[derive(SystemParam)]
struct WriteEffects<'w> {
    updates: MessageWriter<'w, Reconcile>,
    changed: MessageWriter<'w, Changed>,
    cleanup: MessageWriter<'w, CleanupRequest>,
}

fn finish(
    mut completed: MessageReader<WriteCompleted>,
    mut roots: Query<(&Root, &Scope, &Writing, &mut State, &mut Revision)>,
    states: Query<&OperationState>,
    installs: Query<&InstallRequest>,
    mut effects: WriteEffects,
    mut commands: Commands,
) {
    for completion in completed.read() {
        let ticket = &completion.ticket;
        let Ok((root, scope, writing, mut state, mut revision)) = roots.get_mut(ticket.owner)
        else {
            continue;
        };
        if root.0 != ticket.directory
            || scope.0 != *ticket
            || writing.ticket != *ticket
            || writing.operation != completion.operation
            || writing.revision != completion.revision
        {
            continue;
        }
        let result = if states
            .get(completion.operation)
            .is_ok_and(|state| *state == OperationState::Canceled)
        {
            Err("extension operation canceled".into())
        } else if *revision != writing.base {
            Err("extension revision conflict".into())
        } else {
            completion.result.clone()
        };
        match &result {
            Ok(()) => {
                if writing.managed {
                    commands.trigger(StoreWriteResult::<CatalogStore>::ok(
                        ticket.owner,
                        completion.revision,
                    ));
                } else {
                    if state.saving == Some(completion.revision) {
                        state.loaded = Some(completion.revision);
                        state.saving = None;
                        state.error = None;
                    }
                }
                *revision = Revision(completion.revision);
                effects.updates.write(Reconcile {
                    ticket: ticket.clone(),
                    snapshot: writing.snapshot.clone(),
                    revision: *revision,
                });
                commands
                    .entity(ticket.owner)
                    .remove::<(WriteError, RepairRequired, RepairSuspended)>();
                effects.changed.write(Changed(ticket.owner));
                if let Some((id, profile)) = &writing.cleanup {
                    effects.cleanup.write(CleanupRequest {
                        ticket: ticket.clone(),
                        id: id.clone(),
                        profile: profile.clone(),
                        package: !installs
                            .iter()
                            .any(|install| install.ticket == *ticket && install.id == *id)
                            && !writing.snapshot.entries.iter().any(|entry| entry.id == *id),
                    });
                }
            }
            Err(error) => {
                if writing.managed {
                    commands.trigger(StoreWriteResult::<CatalogStore>::err(
                        ticket.owner,
                        completion.revision,
                        error.clone(),
                    ));
                } else if completion.result.is_ok() {
                    if state.saving == Some(completion.revision) {
                        state.saving = None;
                        state.dirty =
                            Some(state.dirty.unwrap_or_default().max(completion.revision));
                        state.error = Some(error.clone());
                    }
                    commands
                        .entity(ticket.owner)
                        .remove::<RepairSuspended>()
                        .insert(RepairRequired);
                } else if *revision == writing.base {
                    *state = writing.before.clone();
                } else {
                    if state.saving == Some(completion.revision) {
                        state.saving = None;
                        state.dirty =
                            Some(state.dirty.unwrap_or_default().max(completion.revision));
                        state.error = Some(error.clone());
                    }
                }
                commands
                    .entity(ticket.owner)
                    .insert(WriteError(error.clone()));
            }
        }
        commands.trigger(OperationCompleted::from_result(
            completion.operation,
            &result,
        ));
        commands
            .entity(completion.operation)
            .try_remove::<(Pending, Queued)>();
        commands.entity(ticket.owner).remove::<Writing>();
    }
}

fn reconcile(mut updates: MessageReader<Reconcile>, mut reconciler: Reconciler) {
    for update in updates.read() {
        reconciler.apply(update);
    }
}

fn evidence(
    mut roots: Query<(Entity, &Scope, &mut State, &mut Revision, &PreparedEvidence), With<Loaded>>,
    mut packages: Query<
        (
            Entity,
            &Id,
            &ChildOf,
            &mut SourceHash,
            &mut Permissions,
            &mut OptionalPermissions,
            &mut HostPermissions,
            &mut OptionalHostPermissions,
        ),
        With<Package>,
    >,
    mut associations: Query<
        (Entity, &ProfileId, &ChildOf, Has<Enabled>, &mut Grants),
        With<Association>,
    >,
    mut changed: MessageWriter<Changed>,
    mut commands: Commands,
) {
    for (owner, _, mut state, mut revision, evidence) in &mut roots {
        let mut touched = false;
        for evidence in &evidence.0 {
            for (
                entity,
                id,
                parent,
                mut hash,
                mut permissions,
                mut optional_permissions,
                mut host_permissions,
                mut optional_host_permissions,
            ) in &mut packages
            {
                if parent.parent() != owner || id.0 != evidence.id {
                    continue;
                }
                if let Some(source_hash) = &evidence.source_hash
                    && hash.0.is_empty()
                {
                    hash.0 = source_hash.clone();
                    touched = true;
                }
                if let Some(declared) = &evidence.declared_permissions {
                    permissions.0.clone_from(declared);
                    touched = true;
                }
                if let Some(optional) = &evidence.optional_permissions {
                    optional_permissions.0.clone_from(optional);
                    touched = true;
                }
                if let Some(hosts) = &evidence.host_permissions {
                    host_permissions.0.clone_from(hosts);
                    touched = true;
                }
                if let Some(optional_hosts) = &evidence.optional_host_permissions {
                    optional_host_permissions.0.clone_from(optional_hosts);
                    touched = true;
                }
                if evidence.grant_enabled_profiles {
                    for (_, _, parent, enabled, mut grants) in &mut associations {
                        if parent.parent() == entity && enabled {
                            grants.0 = ExtensionGrants {
                                permissions: permissions.0.clone(),
                                host_permissions: host_permissions.0.clone(),
                            };
                            touched = true;
                        }
                    }
                }
                if let Some(error) = &evidence.error {
                    for (association, profile, parent, _, _) in &associations {
                        if parent.parent() == entity && profile.0 == evidence.profile {
                            commands.entity(association).remove::<Enabled>();
                            commands.entity(entity).insert(WriteError(error.clone()));
                            touched = true;
                        }
                    }
                }
            }
        }
        commands.entity(owner).remove::<PreparedEvidence>();
        if touched {
            *revision = revision.saturating_next();
            let revision = state
                .loaded
                .unwrap_or_default()
                .max(state.dirty.unwrap_or_default())
                .max(state.saving.unwrap_or_default());
            state.dirty = Some(revision.saturating_add(1));
            changed.write(Changed(owner));
        }
    }
}
