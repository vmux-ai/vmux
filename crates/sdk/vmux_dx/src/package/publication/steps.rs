use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState, Ready};

use super::{
    Aborting, Backup, DecideStep, Drained, Failed, Io, IoRequest, Move, MoveRow, Owner,
    Publication, Purpose, PurposeKind, Received, State,
};
use crate::debug::jobs::{Flight, FlightPending};
use crate::execution::Failure;
use crate::reset::jobs::Rename;
use crate::storage_runtime::jobs::{Done, Inspect, PathMetadata, Remove};

pub(super) struct StepsPlugin;

impl bevy_app::Plugin for StepsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            ((adopt, inspect).chain(), (rollback, advance).chain())
                .chain()
                .in_set(DecideStep::Apply),
        );
    }
}

fn adopt(
    done: Query<(Entity, &Owner, &Purpose, &Done), With<Received>>,
    moves: Query<MoveRow, With<Move>>,
    mut commands: Commands,
) {
    for (receipt, _, purpose, _) in &done {
        let (target, state) = match purpose {
            Purpose {
                kind: PurposeKind::Backup,
                entity: Some(entity),
            } => (*entity, State::BackedUp),
            Purpose {
                kind: PurposeKind::Publish,
                entity: Some(entity),
            } => (*entity, State::Published),
            Purpose {
                kind: PurposeKind::Remove,
                entity: Some(entity),
            } => {
                let Ok(row) = moves.get(*entity) else {
                    continue;
                };
                (
                    *entity,
                    if row.backup.is_some() {
                        State::Restoring
                    } else {
                        State::Restored
                    },
                )
            }
            Purpose {
                kind: PurposeKind::Restore,
                entity: Some(entity),
            } => (*entity, State::Restored),
            _ => continue,
        };
        commands.entity(target).insert(state);
        if state == State::Published {
            commands.entity(target).insert(Ready);
        }
        commands.entity(receipt).despawn();
    }
}

fn inspect(
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata), With<Received>>,
    moves: Query<MoveRow, With<Move>>,
    requests: Query<&Publication>,
    aborting: Query<(), With<Aborting>>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (receipt, owner, purpose, metadata) in &metadata {
        let target = match purpose {
            Purpose {
                kind: PurposeKind::Inspect,
                entity: Some(entity),
            }
            | Purpose {
                kind: PurposeKind::Rollback,
                entity: Some(entity),
            }
            | Purpose {
                kind: PurposeKind::BackupProbe,
                entity: Some(entity),
            } => *entity,
            _ => continue,
        };
        let Ok(row) = moves.get(target) else {
            continue;
        };
        let (destination, order, backup) = (row.destination, row.order, row.backup);
        let Ok(request) = requests.get(owner.0) else {
            continue;
        };
        if purpose
            .entity
            .as_ref()
            .filter(|_| purpose.kind == PurposeKind::Inspect)
            .is_some()
        {
            if aborting.contains(owner.0) {
                commands.entity(target).insert(State::Pending);
            } else if metadata
                .0
                .as_ref()
                .is_some_and(|metadata| metadata.is_symlink())
            {
                commands.entity(target).insert(State::Pending);
                commands.entity(owner.0).insert((
                    Aborting,
                    Failed(Failure::message("Refusing to replace a symlink artifact")),
                ));
            } else if metadata.0.is_some() {
                let backup = request
                    .staging
                    .path()
                    .join(format!(".previous-{}", order.0));
                commands
                    .entity(target)
                    .insert((Backup(backup.clone()), State::BackingUp));
                commands.spawn(IoRequest::from((
                    owner.0,
                    Purpose::from((PurposeKind::Backup, target)),
                    Rename {
                        source: destination.0.clone(),
                        destination: backup,
                    },
                )));
                wake.0.wake_by_ref();
            } else {
                commands.entity(target).insert(State::Prepared);
            }
        } else if purpose
            .entity
            .as_ref()
            .filter(|_| purpose.kind == PurposeKind::BackupProbe)
            .is_some()
        {
            commands.entity(target).insert(if metadata.0.is_some() {
                State::BackedUp
            } else {
                State::Restored
            });
        } else if let Some(metadata) = &metadata.0 {
            commands.entity(target).insert(State::Removing);
            commands.spawn(IoRequest::from((
                owner.0,
                Purpose::from((PurposeKind::Remove, target)),
                Remove {
                    path: destination.0.clone(),
                    directory: metadata.is_dir(),
                    lock: None,
                },
            )));
            wake.0.wake_by_ref();
        } else {
            commands.entity(target).insert(if backup.is_some() {
                State::Restoring
            } else {
                State::Restored
            });
        }
        commands.entity(receipt).despawn();
    }
}

struct NextMove(Option<Entity>);

impl From<(&Query<'_, '_, MoveRow, With<Move>>, Entity, bool)> for NextMove {
    fn from((moves, root, rollback): (&Query<'_, '_, MoveRow, With<Move>>, Entity, bool)) -> Self {
        let mut candidate = None;
        let mut candidate_order = None;
        for item in moves {
            if item.parent.parent() != root {
                continue;
            }
            if rollback
                && matches!(
                    *item.state,
                    State::Pending | State::Inspecting | State::Prepared | State::Restored
                )
            {
                continue;
            }
            if !rollback && *item.state == State::Published {
                continue;
            }
            if candidate_order.is_none_or(|previous| {
                if rollback {
                    item.order.0 > previous
                } else {
                    item.order.0 < previous
                }
            }) {
                candidate = Some(item.entity);
                candidate_order = Some(item.order.0);
            }
        }
        Self(candidate)
    }
}

fn rollback(
    requests: Query<(Entity, &Publication), (Without<Drained>, With<Aborting>)>,
    moves: Query<MoveRow, With<Move>>,
    io_rows: Query<(Entity, &Owner, &OperationState), With<Io>>,
    flights: Query<(&Owner, &Flight)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (root, request) in &requests {
        if io_rows.iter().any(|(_, owner, state)| {
            owner.0 == root && matches!(*state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == root && FlightPending::from(flight).0)
        {
            continue;
        }
        for (row, owner, _) in &io_rows {
            if owner.0 == root {
                commands.entity(row).despawn();
            }
        }
        let Some(row) = NextMove::from((&moves, root, true))
            .0
            .and_then(|entity| moves.get(entity).ok())
        else {
            commands.entity(root).insert(Drained);
            wake.0.wake_by_ref();
            continue;
        };
        let (entity, destination, backup) = (row.entity, row.destination, row.backup);

        match *row.state {
            State::BackupFailed => {
                if let Some(backup) = backup {
                    commands.spawn(IoRequest::from((
                        root,
                        Purpose::from((PurposeKind::BackupProbe, entity)),
                        Inspect(backup.0.clone()),
                    )));
                    wake.0.wake_by_ref();
                } else {
                    commands.entity(entity).insert(State::Restored);
                    wake.0.wake_by_ref();
                }
            }
            State::RestoreFailed => {
                Arc::<AtomicBool>::from(request.staging.as_ref()).store(true, Ordering::Release);
                eprintln!(
                    "Artifact restore failed at {}; retained {}",
                    backup
                        .map_or(destination.0.as_path(), |backup| backup.0.as_path())
                        .display(),
                    request.staging.path().display()
                );
                commands.entity(entity).insert(State::Restored);
                wake.0.wake_by_ref();
            }
            State::Restoring => {
                let Some(backup) = backup else {
                    commands.entity(entity).insert(State::Restored);
                    wake.0.wake_by_ref();
                    continue;
                };
                commands.spawn(IoRequest::from((
                    root,
                    Purpose::from((PurposeKind::Restore, entity)),
                    Rename {
                        source: backup.0.clone(),
                        destination: destination.0.clone(),
                    },
                )));
                wake.0.wake_by_ref();
            }
            State::Removing => {
                Arc::<AtomicBool>::from(request.staging.as_ref()).store(true, Ordering::Release);
                eprintln!(
                    "Artifact rollback failed at {}; retained {}",
                    destination.0.display(),
                    request.staging.path().display()
                );
                commands.entity(entity).insert(if backup.is_some() {
                    State::Restoring
                } else {
                    State::Restored
                });
                wake.0.wake_by_ref();
            }
            State::Restored => {}
            _ => {
                commands.entity(entity).insert(State::RollbackInspect);
                commands.spawn(IoRequest::from((
                    root,
                    Purpose::from((PurposeKind::Rollback, entity)),
                    Inspect(destination.0.clone()),
                )));
                wake.0.wake_by_ref();
            }
        }
    }
}

fn advance(
    requests: Query<(Entity, &Publication), (Without<Drained>, Without<Aborting>)>,
    moves: Query<MoveRow, With<Move>>,
    io_rows: Query<(Entity, &Owner, &OperationState), With<Io>>,
    flights: Query<(&Owner, &Flight)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (root, request) in &requests {
        if io_rows.iter().any(|(_, owner, state)| {
            owner.0 == root && matches!(*state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        if flights
            .iter()
            .any(|(owner, flight)| owner.0 == root && FlightPending::from(flight).0)
        {
            continue;
        }
        for (row, owner, _) in &io_rows {
            if owner.0 == root {
                commands.entity(row).despawn();
            }
        }
        let rollback = false;
        let Some(row) = NextMove::from((&moves, root, rollback))
            .0
            .and_then(|entity| moves.get(entity).ok())
        else {
            commands.entity(root).insert(Drained);
            if !rollback {
                commands.entity(root).insert(Ready);
            }
            wake.0.wake_by_ref();
            continue;
        };
        let (entity, source, destination, state) =
            (row.entity, row.source, row.destination, row.state);

        match *state {
            State::Pending => {
                if !source.0.starts_with(request.staging.path())
                    || source.0.parent() != Some(request.staging.path())
                {
                    commands.entity(root).insert((
                        Aborting,
                        Failed(Failure::message("Publication source is outside staging")),
                    ));
                    wake.0.wake_by_ref();
                    continue;
                }
                commands.entity(entity).insert(State::Inspecting);
                commands.spawn(IoRequest::from((
                    root,
                    Purpose::from((PurposeKind::Inspect, entity)),
                    Inspect(destination.0.clone()),
                )));
                wake.0.wake_by_ref();
            }
            State::Prepared | State::BackedUp => {
                commands.entity(entity).insert(State::Publishing);
                commands.spawn(IoRequest::from((
                    root,
                    Purpose::from((PurposeKind::Publish, entity)),
                    Rename {
                        source: source.0.clone(),
                        destination: destination.0.clone(),
                    },
                )));
                wake.0.wake_by_ref();
            }
            _ => {}
        }
    }
}
