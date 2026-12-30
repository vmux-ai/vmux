use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;
use vmux_os::installer::store::{PackageDir, PackageLayout, Receipt};
use vmux_tool::io::{InspectLink, InspectLinkOutcome, ReadFile};

use super::jobs::{Remove as RemovePackage, RemoveOutcome, Unlink, UnlinkOutcome};
use super::{
    BinLink, Lease, LinksPlanned, Observed, PendingRemoval, PreparationPhase, ProbeFailure,
    ReceiptProbe, RemovalRequested, Removed, Removing, Unlinking,
};

pub(super) struct RemovalPlugin;

impl Plugin for RemovalPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Unlink, Phase::Delete)
                .chain()
                .in_set(PreparationPhase::RemoveFinish),
        )
        .add_systems(Update, remove.in_set(PreparationPhase::RemoveStart))
        .add_systems(
            Update,
            (links, unlink, unlinked).chain().in_set(Phase::Unlink),
        )
        .add_systems(
            Update,
            (delete_directory, removed).chain().in_set(Phase::Delete),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Unlink,
    Delete,
}

fn remove(
    requests: Populated<
        (Entity, &PendingRemoval, &OperationState),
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
            OperationBundle::named("acp.package.removal.receipt").running(),
            ReadFile {
                path: PackageDir::from((&request.store, &request.name))
                    .0
                    .join("vmux-receipt.json"),
                limit: 1024 * 1024,
            },
        ));
    }
}

fn links(
    requests: Populated<
        (Entity, &PendingRemoval, &OperationState),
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
                let path = PackageLayout::from(&request.store)
                    .bin_dir
                    .join(name.as_ref());
                let expected = PackageDir::from((&request.store, &request.name))
                    .0
                    .join(AsRef::<Path>::as_ref(binary));
                commands.spawn((
                    OperationBundle::named("acp.package.bin.inspect").running(),
                    OperationRetained,
                    ChildOf(entity),
                    OperationTarget::new(entity),
                    BinLink {
                        path: path.clone(),
                        expected: expected.clone(),
                    },
                    InspectLink {
                        source: expected,
                        target: path,
                    },
                ));
            }
        }
    }
}

fn unlink(
    links: Populated<
        (
            Entity,
            &BinLink,
            Option<&InspectLinkOutcome>,
            Option<&BlockingTaskFailed<InspectLinkOutcome>>,
            &OperationState,
        ),
        (
            Without<Observed>,
            Or<(
                With<InspectLinkOutcome>,
                With<BlockingTaskFailed<InspectLinkOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, link, outcome, failed, state) in &links {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(InspectLinkOutcome, BlockingTaskFailed<InspectLinkOutcome>)>();
        let facts = match (outcome, failed) {
            (Some(InspectLinkOutcome(Ok(facts))), _) => facts,
            (Some(InspectLinkOutcome(Err(error))), _) => {
                commands.entity(entity).insert((
                    Observed,
                    ProbeFailure(error.clone()),
                    OperationState::Failed,
                ));
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    Observed,
                    ProbeFailure(failed.error.to_string()),
                    OperationState::Failed,
                ));
                continue;
            }
            (None, None) => continue,
        };
        if facts.target_type.is_some_and(|kind| kind.is_symlink())
            && facts.target.as_ref() == Some(&facts.source)
        {
            commands.entity(entity).insert((
                Unlinking,
                Unlink {
                    path: link.path.clone(),
                    expected: link.expected.clone(),
                },
            ));
        } else {
            commands
                .entity(entity)
                .insert((Observed, OperationState::Succeeded));
        }
    }
}

fn unlinked(
    links: Populated<
        (
            Entity,
            Option<&UnlinkOutcome>,
            Option<&BlockingTaskFailed<UnlinkOutcome>>,
            &OperationState,
        ),
        (
            With<Unlinking>,
            Or<(With<UnlinkOutcome>, With<BlockingTaskFailed<UnlinkOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &links {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(UnlinkOutcome(Err(error))) = outcome {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        } else if let Some(failed) = failed {
            commands
                .entity(entity)
                .insert(ProbeFailure(failed.error.to_string()));
        }
        commands
            .entity(entity)
            .remove::<(Unlinking, UnlinkOutcome, BlockingTaskFailed<UnlinkOutcome>)>()
            .insert((Observed, OperationState::Succeeded));
    }
}

fn delete_directory(
    requests: Populated<
        (Entity, &PendingRemoval, &OperationState),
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
            RemovePackage {
                store: request.store.clone(),
                name: request.name.clone(),
            },
        ));
    }
}

fn removed(
    requests: Populated<
        (
            Entity,
            Option<&RemoveOutcome>,
            Option<&BlockingTaskFailed<RemoveOutcome>>,
            &OperationState,
        ),
        (
            With<Removing>,
            Or<(With<RemoveOutcome>, With<BlockingTaskFailed<RemoveOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(RemoveOutcome, BlockingTaskFailed<RemoveOutcome>)>();
        match (outcome, failed) {
            (Some(RemoveOutcome(Ok(()))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Succeeded, Removed(Ok(()))));
            }
            (Some(RemoveOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Removed(Err(error.clone()))));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Removed(Err(failed.error.to_string())),
                ));
            }
            (None, None) => {}
        }
    }
}
