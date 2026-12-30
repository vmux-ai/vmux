use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

use vmux_os::installer::temporary::TemporaryExclusive;

use super::jobs::{CloseStaging, CloseStagingOutcome, CreateStaging, Staging, StagingTransfer};
use super::{
    CleanupFailure, ClosingStaging, ConfigurationPending, InspectRequest, Lease, OwnerRetired,
    PendingInstall, PendingRemoval, Prepared, Released, Removed, RetiringStaging, Scopes,
    StagingFor, Transfer,
};

pub(super) struct CleanupPlugin;

impl Plugin for CleanupPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            PostUpdate,
            (Phase::Staging, Phase::Release)
                .chain()
                .after(vmux_job::JobSet::Cleanup),
        )
        .add_systems(
            PostUpdate,
            (adopt, retire_staging, close_staging, closed)
                .chain()
                .in_set(Phase::Staging),
        )
        .add_systems(PostUpdate, release.in_set(Phase::Release));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Staging,
    Release,
}

fn adopt(
    transfers: Populated<(Entity, &StagingTransfer, Has<CreateStaging>)>,
    captured: Query<&OperationTarget, With<vmux_job::Capture>>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, transfer, pending) in &transfers {
        if let Ok(staging) = transfer.receiver.try_recv() {
            commands.spawn((
                Name::new("ACP staging custody"),
                OperationBundle::named("acp.package.staging").running(),
                OperationRetained,
                staging.clone(),
                StagingFor(entity),
            ));
            commands
                .entity(entity)
                .insert(staging)
                .remove::<StagingTransfer>();
        } else if !pending && !captured.iter().any(|target| target.entity() == entity) {
            commands.entity(entity).remove::<StagingTransfer>();
        } else {
            continue;
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn retire_staging(
    staging: Populated<(Entity, &StagingFor), Without<RetiringStaging>>,
    owners: Query<&OperationState>,
    mut commands: Commands,
) {
    for (entity, owner) in &staging {
        if owners
            .get(owner.0)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        if let Ok(mut owner) = commands.get_entity(owner.0) {
            owner.remove::<Staging>();
        }
        commands.entity(entity).insert(RetiringStaging);
    }
}

fn close_staging(
    staging: Populated<
        (Entity, &Staging),
        (
            With<RetiringStaging>,
            Without<ClosingStaging>,
            Without<CleanupFailure>,
        ),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, staging) in &staging {
        if TemporaryExclusive::from(staging).0 {
            commands.entity(entity).insert((
                ClosingStaging,
                CloseStaging {
                    staging: staging.clone(),
                },
            ));
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn closed(
    staging: Populated<
        (
            Entity,
            &StagingFor,
            Option<&CloseStagingOutcome>,
            Option<&BlockingTaskFailed<CloseStagingOutcome>>,
        ),
        (
            With<ClosingStaging>,
            Or<(
                With<CloseStagingOutcome>,
                With<BlockingTaskFailed<CloseStagingOutcome>>,
            )>,
        ),
    >,
    owners: Query<&OperationState>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, owner, outcome, failed) in &staging {
        match (outcome, failed) {
            (Some(CloseStagingOutcome(Ok(()))), _) => {
                commands.entity(entity).despawn();
            }
            (Some(CloseStagingOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .remove::<(
                        ClosingStaging,
                        CloseStagingOutcome,
                        BlockingTaskFailed<CloseStagingOutcome>,
                    )>()
                    .insert((
                        CleanupFailure,
                        OperationState::Failed,
                        vmux_ecs::OperationError(format!("ACP staging cleanup failed: {error}")),
                    ));
                if let Ok(state) = owners.get(owner.0)
                    && let Ok(mut parent) = commands.get_entity(owner.0)
                {
                    parent.insert(Prepared(Err(format!(
                        "ACP staging cleanup failed: {error}"
                    ))));
                    if *state != OperationState::Canceled {
                        parent.insert(OperationState::Failed);
                    }
                }
            }
            (None, Some(failed)) => {
                let error = failed.error.to_string();
                commands
                    .entity(entity)
                    .remove::<(
                        ClosingStaging,
                        CloseStagingOutcome,
                        BlockingTaskFailed<CloseStagingOutcome>,
                    )>()
                    .insert((
                        CleanupFailure,
                        OperationState::Failed,
                        vmux_ecs::OperationError(format!("ACP staging cleanup failed: {error}")),
                    ));
                if let Ok(state) = owners.get(owner.0)
                    && let Ok(mut parent) = commands.get_entity(owner.0)
                {
                    parent.insert(Prepared(Err(format!(
                        "ACP staging cleanup failed: {error}"
                    ))));
                    if *state != OperationState::Canceled {
                        parent.insert(OperationState::Failed);
                    }
                }
            }
            (None, None) => continue,
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}

fn release(
    requests: Populated<
        (
            Entity,
            &OperationState,
            Option<&Children>,
            Has<OwnerRetired>,
            Has<PendingRemoval>,
            Has<ConfigurationPending>,
            Has<CreateStaging>,
            Has<StagingTransfer>,
        ),
        (
            Or<(With<PendingInstall>, With<PendingRemoval>)>,
            Without<Released>,
        ),
    >,
    inputs: Query<(
        Option<&PendingInstall>,
        Option<&PendingRemoval>,
        Option<&Scopes>,
    )>,
    mut inspections: MessageWriter<InspectRequest>,
    captured: Query<&OperationTarget, With<vmux_job::Capture>>,
    staging: Query<&StagingFor>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, state, children, retired, removal, configuration, pending_create, has_transfer) in
        &requests
    {
        if pending_create || has_transfer || staging.iter().any(|owner| owner.0 == entity) {
            continue;
        }
        if !matches!(
            state,
            OperationState::Succeeded | OperationState::Failed | OperationState::Canceled
        ) || captured.iter().any(|target| {
            target.entity() == entity
                || children.is_some_and(|children| children.contains(&target.entity()))
        }) {
            continue;
        }
        if let Ok((request, remove, scopes)) = inputs.get(entity) {
            let input = match (request, remove) {
                (Some(request), _) => Some((request.store.root.clone(), request.agent.id.clone())),
                (_, Some(remove)) => Some((remove.store.root.clone(), remove.name.to_string())),
                _ => None,
            };
            if let Some((agents, id)) = input {
                inspections.write(InspectRequest {
                    agents,
                    id,
                    scopes: scopes.map(|scopes| scopes.0.clone()).unwrap_or_default(),
                });
            }
        }
        if retired {
            commands.entity(entity).despawn();
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            continue;
        }
        let mut operation = commands.entity(entity);
        operation.remove::<(Staging, Transfer)>().insert(Released);
        if !configuration {
            operation.remove::<Lease>();
        }
        if *state == OperationState::Canceled {
            if removal {
                operation.insert(Removed(Err("ACP package removal canceled".into())));
            } else {
                operation.insert(Prepared(Err("ACP package preparation canceled".into())));
            }
        }
        if let Some(wake) = &wake {
            wake.0.wake_by_ref();
        }
    }
}
