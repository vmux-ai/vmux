use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationRetained, OperationState, OperationTarget};

use super::{
    CapturedKind, CleanupFailed, Disable, DiscoveryOutput, Enable, Failure, File, ImportedCount,
    MovingFile, Mutation, MutationFinished, Ready, Relocated, RemoveLinks, ReturnedFile, Source,
    Work,
};
use crate::dotfiles::{
    AdoptDotfile, AdoptedDotfile, AppliedEnabledDotfiles, DisabledDotfilePackage,
    DiscoveredDotfilePackages, DotfilePlan, ImportAvailableDotfiles, ImportedAvailableDotfiles,
    LinkedDotfilePackage, UnlinkedDotfilePackage,
};
use vmux_tool::storage::ReadSpec;
use vmux_tool::{ToolOperationFailed, ToolOperationFinished, ToolOperationSucceeded};

pub(super) struct FinishPlugin;

impl Plugin for FinishPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (read_only, mutations, available, adoption).after(vmux_job::JobSet::Cleanup),
        );
    }
}

fn read_only(
    work: Query<
        (
            Entity,
            &Work,
            &OperationState,
            Option<&Children>,
            Option<&Failure>,
            Option<&DotfilePlan>,
            Option<&DiscoveryOutput>,
            Has<Ready>,
            Has<ReadSpec>,
        ),
        Without<Mutation>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    child_states: Query<&OperationState>,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, original, state, children, failure, plan, discovery, ready, reading) in &work {
        if failure.is_some() || *state == OperationState::Canceled {
            if let Some(children) = children {
                for child in children {
                    if child_states.contains(*child) {
                        commands.entity(*child).try_insert(OperationState::Canceled);
                    }
                }
            }
        } else if !ready {
            continue;
        }
        if reading
            || captures.iter().any(|target| {
                target.entity() == entity
                    || children.is_some_and(|children| children.contains(&target.entity()))
            })
        {
            continue;
        }
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            if failure.is_some() || *state == OperationState::Canceled {
                requester.insert((
                    ToolOperationFailed(
                        failure
                            .map(|failure| failure.0.clone())
                            .unwrap_or_else(|| "dotfile operation canceled".into()),
                    ),
                    ToolOperationFinished,
                ));
            } else if let Some(plan) = plan {
                requester.insert((
                    plan.clone(),
                    OperationState::Succeeded,
                    ToolOperationSucceeded(String::new()),
                    ToolOperationFinished,
                ));
            } else if let Some(discovery) = discovery {
                requester.insert((
                    DiscoveredDotfilePackages {
                        packages: discovery.0.clone(),
                    },
                    OperationState::Succeeded,
                    ToolOperationSucceeded(String::new()),
                    ToolOperationFinished,
                ));
            }
            if !original.retained {
                requester.remove::<OperationRetained>();
            }
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn mutations(
    work: Query<
        (
            Entity,
            &Work,
            &MutationFinished,
            Option<&Failure>,
            Has<Enable>,
            Has<Disable>,
            Has<RemoveLinks>,
        ),
        (
            With<Mutation>,
            Without<CleanupFailed>,
            Without<CapturedKind<ImportAvailableDotfiles>>,
            Without<CapturedKind<AdoptDotfile>>,
        ),
    >,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, original, count, failure, enabling, disabling, removing) in &work {
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            if let Some(failure) = failure {
                requester.insert((
                    ToolOperationFailed(failure.0.clone()),
                    ToolOperationFinished,
                ));
            } else if enabling {
                requester.insert((
                    LinkedDotfilePackage { files: count.0 },
                    ToolOperationSucceeded(format!("linked {} file(s)", count.0)),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            } else if disabling {
                requester.insert((
                    DisabledDotfilePackage { files: count.0 },
                    ToolOperationSucceeded(format!("unlinked {} file(s)", count.0)),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            } else if removing {
                requester.insert((
                    UnlinkedDotfilePackage { files: count.0 },
                    ToolOperationSucceeded(format!("unlinked {} file(s)", count.0)),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            } else {
                requester.insert((
                    AppliedEnabledDotfiles { files: count.0 },
                    ToolOperationSucceeded(String::new()),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            }
            if !original.retained {
                requester.remove::<OperationRetained>();
            }
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn adoption(
    work: Query<
        (Entity, &Work, Option<&Children>, Option<&Failure>),
        (
            With<CapturedKind<AdoptDotfile>>,
            With<MutationFinished>,
            Without<CleanupFailed>,
        ),
    >,
    files: Query<
        (
            &ChildOf,
            &Source,
            Has<MovingFile>,
            Has<Relocated>,
            Has<ReturnedFile>,
        ),
        With<File>,
    >,
    captures: Query<&OperationTarget, With<vmux_job::JobCapture>>,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, original, children, failure) in &work {
        let mut destination = None;
        let mut pending = false;
        for (owner, source, moving, relocated, returned) in &files {
            if owner.parent() != entity {
                continue;
            }
            destination = Some(source.0.clone());
            pending |= moving || failure.is_some() && relocated && !returned;
        }
        if pending
            || captures.iter().any(|target| {
                target.entity() == entity
                    || children.is_some_and(|children| children.contains(&target.entity()))
            })
        {
            continue;
        }
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            if let Some(failure) = failure {
                requester.insert((
                    ToolOperationFailed(failure.0.clone()),
                    ToolOperationFinished,
                ));
            } else if let Some(path) = destination {
                requester.insert((
                    AdoptedDotfile { path: path.clone() },
                    ToolOperationSucceeded(path.display().to_string()),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            }
            if !original.retained {
                requester.remove::<OperationRetained>();
            }
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn available(
    work: Query<
        (Entity, &Work, &ImportedCount, Option<&Failure>),
        (
            With<CapturedKind<ImportAvailableDotfiles>>,
            With<MutationFinished>,
            Without<CleanupFailed>,
        ),
    >,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, original, imported, failure) in &work {
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            if let Some(failure) = failure {
                requester.insert((
                    ToolOperationFailed(failure.0.clone()),
                    ToolOperationFinished,
                ));
            } else {
                requester.insert((
                    ImportedAvailableDotfiles {
                        packages: imported.0,
                    },
                    ToolOperationSucceeded(format!("imported {} dotfile package(s)", imported.0)),
                    ToolOperationFinished,
                    OperationState::Succeeded,
                ));
            }
            if !original.retained {
                requester.remove::<OperationRetained>();
            }
        }
        commands.entity(entity).despawn();
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
