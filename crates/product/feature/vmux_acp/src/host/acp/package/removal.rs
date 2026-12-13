use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::store::Receipt;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};
use vmux_tool::io::{InspectLink, ReadFile};

use super::{
    BinLink, Lease, LinksPlanned, Observed, PreparationPhase, ProbeFailure, ReceiptProbe,
    RemovalRequested, RemoveRequest, Removed, Removing, Unlinking,
};
use crate::driver::package::{Remove as RemovePackage, Unlink};

pub(super) struct RemovalPlugin;

impl Plugin for RemovalPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, remove.in_set(PreparationPhase::RemoveStart))
            .add_systems(
                Update,
                (links, unlink, unlinked, delete_directory, removed)
                    .chain()
                    .in_set(PreparationPhase::RemoveFinish),
            );
    }
}

fn remove(
    requests: Query<
        (Entity, &RemoveRequest, &OperationState),
        (With<Lease>, Without<RemovalRequested>, Without<Removed>),
    >,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).insert(RemovalRequested);
        commands.spawn((
            ReceiptProbe,
            ChildOf(entity),
            OperationRetained,
            OperationTarget::new(entity),
            Operation::bundle("acp.package.removal.receipt")
                .unwrap()
                .running(),
            JobRequest(ReadFile {
                path: request
                    .store
                    .package_dir(&request.name)
                    .join("vmux-receipt.json"),
                limit: 1024 * 1024,
            }),
        ));
    }
}

fn links(
    requests: Query<
        (Entity, &RemoveRequest, &OperationState),
        (
            With<RemovalRequested>,
            Without<LinksPlanned>,
            Without<Removed>,
        ),
    >,
    receipts: Query<
        (
            &ChildOf,
            Has<Observed>,
            Option<&Receipt>,
            Option<&ProbeFailure>,
        ),
        With<ReceiptProbe>,
    >,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let Some((_, observed, receipt, failure)) = receipts
            .iter()
            .find(|(parent, _, _, _)| parent.parent() == entity)
        else {
            continue;
        };
        if !observed {
            continue;
        }
        if let Some(failure) = failure {
            commands
                .entity(entity)
                .insert((OperationState::Failed, Removed(Err(failure.0.clone()))));
            continue;
        }
        commands.entity(entity).insert(LinksPlanned);
        if let Some(receipt) = receipt {
            for (name, binary) in &receipt.bin {
                let path = request.store.bin_dir().join(name.as_str());
                let expected = request
                    .store
                    .package_dir(&request.name)
                    .join(binary.as_path());
                commands.spawn((
                    Operation::bundle("acp.package.bin.inspect")
                        .unwrap()
                        .running(),
                    OperationRetained,
                    ChildOf(entity),
                    OperationTarget::new(entity),
                    BinLink {
                        path: path.clone(),
                        expected: expected.clone(),
                    },
                    JobRequest(InspectLink {
                        source: expected,
                        target: path,
                    }),
                ));
            }
        }
    }
}

fn unlink(
    links: Query<(Entity, &BinLink, &JobResult<InspectLink>, &OperationState), Without<Observed>>,
    mut commands: Commands,
) {
    for (entity, link, result, state) in &links {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<JobResult<InspectLink>>();
        let facts = match &result.0 {
            Ok(Ok(facts)) => facts,
            Ok(Err(error)) | Err(error) => {
                commands.entity(entity).insert((
                    Observed,
                    ProbeFailure(error.clone()),
                    OperationState::Failed,
                ));
                continue;
            }
        };
        if facts.target_type.is_some_and(|kind| kind.is_symlink())
            && facts.target.as_ref() == Some(&facts.source)
        {
            commands.entity(entity).insert((
                Unlinking,
                JobRequest(Unlink {
                    path: link.path.clone(),
                    expected: link.expected.clone(),
                }),
            ));
        } else {
            commands
                .entity(entity)
                .insert((Observed, OperationState::Succeeded));
        }
    }
}

fn unlinked(
    links: Query<(Entity, &JobResult<Unlink>, &OperationState), With<Unlinking>>,
    mut commands: Commands,
) {
    for (entity, result, state) in &links {
        if *state != OperationState::Running {
            continue;
        }
        if let Ok(Err(error)) | Err(error) = &result.0 {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        }
        commands
            .entity(entity)
            .remove::<(Unlinking, JobResult<Unlink>)>()
            .insert((Observed, OperationState::Succeeded));
    }
}

fn delete_directory(
    requests: Query<
        (Entity, &RemoveRequest, &OperationState),
        (With<LinksPlanned>, Without<Removing>, Without<Removed>),
    >,
    links: Query<(&ChildOf, Has<Observed>, Option<&ProbeFailure>), With<BinLink>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut pending = false;
        let mut failure = None;
        for (parent, observed, error) in &links {
            if parent.parent() == entity {
                pending |= !observed;
                if let Some(error) = error {
                    failure = Some(error.0.clone());
                }
            }
        }
        if pending {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .insert((OperationState::Failed, Removed(Err(error))));
            continue;
        }
        commands.entity(entity).insert((
            Removing,
            JobRequest(RemovePackage {
                store: request.store.clone(),
                name: request.name.clone(),
            }),
        ));
    }
}

fn removed(
    requests: Query<(Entity, &JobResult<RemovePackage>, &OperationState), With<Removing>>,
    mut commands: Commands,
) {
    for (entity, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<JobResult<RemovePackage>>();
        match &result.0 {
            Ok(Ok(())) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Succeeded, Removed(Ok(()))));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Removed(Err(error.clone()))));
            }
        }
    }
}
