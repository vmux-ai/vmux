use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::BlockingTaskFailed;
use vmux_os::installer::activation::{
    self, Activation, Completed as ActivationComplete, RestoreFailed,
};
use vmux_os::installer::store::PackageDir;
use vmux_tool::io::{WriteFile, WriteFileOutcome};

use super::jobs::{WriteReceipt, WriteReceiptOutcome};
use super::{
    Activating, AgentReceipt, AgentWriting, ArtifactReceipt, BinLink, Configuring, Downloading,
    Executables, Executing, Extracting, FileProbe, Lease, Node, NpmConfig, PendingInstall,
    PendingRemoval, Plan, PreparationPhase, Prepared, Publishing, Ready, ReceiptProbe,
    RetriedRestore, Scopes, Transfer, Uv,
};
use crate::host::acp::InstallState;

pub(super) struct ActivatePlugin;

impl Plugin for ActivatePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Recover, Phase::Finish, Phase::Track)
                .chain()
                .in_set(PreparationPhase::Activate),
        )
        .add_systems(
            Update,
            (failed_activation, retry_restore)
                .chain()
                .in_set(Phase::Recover),
        )
        .add_systems(
            Update,
            (activated, orphan_activation, configured, published)
                .chain()
                .in_set(Phase::Finish),
        )
        .add_systems(
            Update,
            (progress, cancel_children).chain().in_set(Phase::Track),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Recover,
    Finish,
    Track,
}

fn failed_activation(
    requests: Populated<(Entity, &Activating, &OperationState)>,
    failed: Query<&vmux_ecs::OperationError, With<RestoreFailed>>,
    mut commands: Commands,
) {
    for (entity, activation, state) in &requests {
        let Ok(error) = failed.get(activation.0) else {
            continue;
        };
        commands
            .entity(entity)
            .insert(Prepared(Err(error.0.as_str().into())));
        if *state != OperationState::Canceled {
            commands.entity(entity).insert(OperationState::Failed);
        }
    }
}

fn retry_restore(
    activations: Query<(Entity, &Activation), With<RestoreFailed>>,
    pending: Query<(Entity, &Scopes, &OperationState), (Without<Lease>, Without<RetriedRestore>)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut requests: MessageWriter<activation::Retry>,
    mut commands: Commands,
) {
    let mut retried = std::collections::BTreeSet::new();
    for (entity, activation) in &activations {
        let target = PackageDir::from((&activation.store, &activation.name)).0;
        for (requester, scopes, state) in &pending {
            if !matches!(state, OperationState::Pending | OperationState::Running)
                || retried.contains(&requester)
                || !scopes.0.contains(&target)
            {
                continue;
            }
            requests.write(activation::Retry { entity });
            commands.entity(requester).insert(RetriedRestore);
            retried.insert(requester);
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            break;
        }
    }
}

fn activated(
    requests: Populated<(Entity, &Activating, &OperationState)>,
    activations: Query<&ActivationComplete>,
    mut commands: Commands,
) {
    for (entity, activation, state) in &requests {
        let Ok(result) = activations.get(activation.0) else {
            continue;
        };
        commands.entity(activation.0).despawn();
        commands.entity(entity).remove::<Activating>();
        if *state != OperationState::Running {
            continue;
        }
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(Ready);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
            }
        }
    }
}

fn orphan_activation(
    activations: Populated<(Entity, &Activation), With<ActivationComplete>>,
    owners: Query<&Activating>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, activation) in &activations {
        if !owners
            .get(activation.owner)
            .is_ok_and(|owner| owner.0 == entity)
        {
            commands.entity(entity).despawn();
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn configured(
    requests: Query<
        (Entity, Option<&NpmConfig>, &OperationState),
        (
            With<Ready>,
            Without<Configuring>,
            Without<Publishing>,
            Without<Prepared>,
        ),
    >,
    completions: Query<
        (
            Entity,
            Option<&WriteFileOutcome>,
            Option<&BlockingTaskFailed<WriteFileOutcome>>,
            &OperationState,
        ),
        (
            With<Configuring>,
            Or<(
                With<WriteFileOutcome>,
                With<BlockingTaskFailed<WriteFileOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, config, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(config) = config {
            commands.entity(entity).insert((
                Configuring,
                WriteFile {
                    path: config.0.clone(),
                    bytes: b"registry=https://registry.npmjs.org/\nignore-scripts=false\n".to_vec(),
                },
            ));
        } else {
            commands.entity(entity).insert(Publishing);
        }
    }
    for (entity, outcome, failed, state) in &completions {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(WriteFileOutcome, BlockingTaskFailed<WriteFileOutcome>)>();
        match (outcome, failed) {
            (Some(WriteFileOutcome(Ok(()))), _) => {
                commands.entity(entity).insert(Publishing);
            }
            (Some(WriteFileOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Prepared(Err(failed.error.to_string())),
                ));
            }
            (None, None) => {}
        }
    }
}

fn published(
    requests: Query<
        (
            Entity,
            &PendingInstall,
            &Plan,
            Option<&AgentReceipt>,
            &OperationState,
        ),
        (With<Publishing>, Without<AgentWriting>, Without<Prepared>),
    >,
    completed: Query<
        (
            Entity,
            &Plan,
            Option<&WriteReceiptOutcome>,
            Option<&BlockingTaskFailed<WriteReceiptOutcome>>,
            &OperationState,
        ),
        (
            With<AgentWriting>,
            Without<ArtifactReceipt>,
            Or<(
                With<WriteReceiptOutcome>,
                With<BlockingTaskFailed<WriteReceiptOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, plan, receipt, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(receipt) = receipt {
            commands.entity(entity).insert((
                AgentWriting,
                WriteReceipt {
                    directory: PackageDir::from((&request.store, &receipt.0.name)).0,
                    receipt: receipt.0.clone(),
                    staging: None,
                },
            ));
        } else {
            commands
                .entity(entity)
                .insert((OperationState::Succeeded, Prepared(Ok(plan.launch.clone()))));
        }
    }
    for (entity, plan, outcome, failed, state) in &completed {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(WriteReceiptOutcome, BlockingTaskFailed<WriteReceiptOutcome>)>();
        match (outcome, failed) {
            (Some(WriteReceiptOutcome(Ok(()))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Succeeded, Prepared(Ok(plan.launch.clone()))));
            }
            (Some(WriteReceiptOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Prepared(Err(failed.error.to_string())),
                ));
            }
            (None, None) => {}
        }
    }
}

fn progress(
    mut requests: Query<
        (
            Entity,
            &mut InstallState,
            Option<&Transfer>,
            Has<Downloading>,
            Has<Extracting>,
            Has<Executables>,
            Has<Node>,
            Has<Uv>,
            Option<&Prepared>,
        ),
        With<PendingInstall>,
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (_, mut state, transfer, downloading, extracting, executables, node, uv, prepared) in
        &mut requests
    {
        let next = if prepared.is_some_and(|prepared| prepared.0.is_ok()) {
            InstallState::from_phase(vmux_contract::event::InstallPhase::Done, Some(100), "ready")
        } else if downloading {
            let mut latest = None;
            if let Some(transfer) = transfer {
                for progress in transfer.0.try_iter() {
                    latest = Some(progress);
                }
            }
            let percent = latest
                .and_then(|progress| {
                    progress
                        .total
                        .filter(|total| *total > 0)
                        .map(|total| ((progress.bytes.saturating_mul(100) / total).min(100)) as u8)
                })
                .or(state.pct);
            let message = if node {
                "downloading Node runtime"
            } else if uv {
                "downloading uv runtime"
            } else {
                "downloading"
            };
            InstallState::from_phase(
                vmux_contract::event::InstallPhase::Downloading,
                percent,
                message,
            )
        } else if extracting || executables {
            let message = if node {
                "extracting Node runtime"
            } else if uv {
                "extracting uv runtime"
            } else {
                "extracting"
            };
            InstallState::from_phase(
                vmux_contract::event::InstallPhase::Extracting,
                None,
                message,
            )
        } else {
            continue;
        };
        if *state != next {
            *state = next;
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn cancel_children(
    parents: Query<&OperationState, Or<(With<PendingInstall>, With<PendingRemoval>)>>,
    mut children: Populated<
        (&ChildOf, &mut OperationState),
        (
            With<Operation>,
            Or<(
                With<ReceiptProbe>,
                With<FileProbe>,
                With<BinLink>,
                With<Executing>,
            )>,
            Without<PendingInstall>,
            Without<PendingRemoval>,
        ),
    >,
) {
    for (owner, mut state) in &mut children {
        if parents
            .get(owner.parent())
            .is_ok_and(|parent| matches!(parent, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        if matches!(*state, OperationState::Pending | OperationState::Running) {
            *state = OperationState::Canceled;
        }
    }
}
