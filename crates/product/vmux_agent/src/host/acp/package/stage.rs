use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::WorkerTaskFailed;
use vmux_os::installer::activation::Activation;
use vmux_os::installer::download::RemoteArtifact;

use super::jobs::{
    CreateStagingOutcome, Download, DownloadOutcome, Extract, ExtractOutcome, MakeExecutable,
    MakeExecutableOutcome, Staging, WriteReceipt, WriteReceiptOutcome,
};
use super::{
    Activating, ArtifactReceipt, ArtifactWritten, Downloading, Executables, Executing, Extracting,
    Observed, PendingInstall, Plan, PreparationPhase, Prepared, ProbeFailure, StagingRequested,
    Transfer,
};

pub(super) struct StagePlugin;

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Acquire, Phase::Finalize)
                .chain()
                .in_set(PreparationPhase::Stage),
        )
        .add_systems(
            Update,
            (staging, downloaded, extracted)
                .chain()
                .in_set(Phase::Acquire),
        )
        .add_systems(
            Update,
            (executable, receipt, receipted)
                .chain()
                .in_set(Phase::Finalize),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Acquire,
    Finalize,
}

fn staging(
    requests: Populated<
        (
            Entity,
            &Plan,
            Option<&Staging>,
            Option<&CreateStagingOutcome>,
            Option<&WorkerTaskFailed<CreateStagingOutcome>>,
            &OperationState,
        ),
        (
            With<StagingRequested>,
            Or<(
                With<CreateStagingOutcome>,
                With<WorkerTaskFailed<CreateStagingOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        match (outcome, failed) {
            (Some(CreateStagingOutcome(Ok(()))), _) => {}
            (Some(CreateStagingOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .remove::<(
                        StagingRequested,
                        CreateStagingOutcome,
                        WorkerTaskFailed<CreateStagingOutcome>,
                    )>()
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
                continue;
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .remove::<(
                        StagingRequested,
                        CreateStagingOutcome,
                        WorkerTaskFailed<CreateStagingOutcome>,
                    )>()
                    .insert((
                        OperationState::Failed,
                        Prepared(Err(failed.error.to_string())),
                    ));
                continue;
            }
            (None, None) => continue,
        }
        let Some(staging) = staging else {
            continue;
        };
        commands.entity(entity).remove::<(
            StagingRequested,
            CreateStagingOutcome,
            WorkerTaskFailed<CreateStagingOutcome>,
        )>();
        let Some(digest) = &plan.digest else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err("ACP package checksum is unavailable".into())),
            ));
            continue;
        };
        let (sender, receiver) = ChannelSender::bounded(64);
        commands.entity(entity).insert((
            staging.clone(),
            Transfer(receiver),
            Downloading,
            Download {
                artifact: RemoteArtifact {
                    url: plan.url.clone(),
                    sha256: digest.clone(),
                },
                staging: staging.clone(),
                relative: PathBuf::from(&plan.filename),
                progress: sender,
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            },
        ));
    }
}

fn downloaded(
    requests: Populated<
        (
            Entity,
            &Plan,
            &Staging,
            Option<&DownloadOutcome>,
            Option<&WorkerTaskFailed<DownloadOutcome>>,
            &OperationState,
        ),
        (
            With<Downloading>,
            Or<(
                With<DownloadOutcome>,
                With<WorkerTaskFailed<DownloadOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Downloading,
            DownloadOutcome,
            WorkerTaskFailed<DownloadOutcome>,
        )>();
        match (outcome, failed) {
            (Some(DownloadOutcome(Ok(()))), _) => {
                commands.entity(entity).insert((
                    Extracting,
                    Extract {
                        staging: staging.clone(),
                        relative: PathBuf::from(&plan.filename),
                        kind: plan.kind,
                        single_name: plan.command.clone(),
                    },
                ));
            }
            (Some(DownloadOutcome(Err(error))), _) => {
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

fn extracted(
    requests: Populated<
        (
            Entity,
            &Plan,
            &Staging,
            Option<&ExtractOutcome>,
            Option<&WorkerTaskFailed<ExtractOutcome>>,
            &OperationState,
        ),
        (
            With<Extracting>,
            Or<(With<ExtractOutcome>, With<WorkerTaskFailed<ExtractOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Extracting, ExtractOutcome, WorkerTaskFailed<ExtractOutcome>)>();
        match (outcome, failed) {
            (Some(ExtractOutcome(Ok(()))), _) => {}
            (Some(ExtractOutcome(Err(error))), _) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
                continue;
            }
            (None, Some(failed)) => {
                commands.entity(entity).insert((
                    OperationState::Failed,
                    Prepared(Err(failed.error.to_string())),
                ));
                continue;
            }
            (None, None) => continue,
        }
        for expected in &plan.expected {
            commands.spawn((
                Executing,
                ChildOf(entity),
                OperationRetained,
                OperationTarget::new(entity),
                OperationBundle::named("acp.package.executable").running(),
                MakeExecutable {
                    staging: staging.clone(),
                    relative: AsRef::<Path>::as_ref(expected).to_path_buf(),
                },
            ));
        }
        commands.entity(entity).insert(Executables);
    }
}

fn executable(
    tasks: Populated<
        (
            Entity,
            Option<&MakeExecutableOutcome>,
            Option<&WorkerTaskFailed<MakeExecutableOutcome>>,
            &OperationState,
        ),
        (
            With<Executing>,
            Or<(
                With<MakeExecutableOutcome>,
                With<WorkerTaskFailed<MakeExecutableOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, state) in &tasks {
        if *state != OperationState::Running {
            continue;
        }
        if let Some(MakeExecutableOutcome(Err(error))) = outcome {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        } else if let Some(failed) = failed {
            commands
                .entity(entity)
                .insert(ProbeFailure(failed.error.to_string()));
        }
        commands
            .entity(entity)
            .remove::<(
                MakeExecutableOutcome,
                WorkerTaskFailed<MakeExecutableOutcome>,
            )>()
            .insert((Observed, OperationState::Succeeded));
    }
}

fn receipt(
    requests: Populated<
        (Entity, &Plan, &Staging, &OperationState),
        (
            With<Executables>,
            Without<ArtifactWritten>,
            Without<ArtifactReceipt>,
            Without<Prepared>,
        ),
    >,
    probes: Query<(&ChildOf, Has<Observed>, Option<&ProbeFailure>), With<Executing>>,
    mut commands: Commands,
) {
    for (entity, plan, staging, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut pending = false;
        let mut failure = None;
        for (parent, observed, error) in &probes {
            if parent.parent() != entity {
                continue;
            }
            pending |= !observed;
            if let Some(error) = error {
                failure = Some(error.0.clone());
            }
        }
        if pending {
            continue;
        }
        if let Some(error) = failure {
            commands
                .entity(entity)
                .insert((OperationState::Failed, Prepared(Err(error))));
            continue;
        }
        commands.entity(entity).insert((
            ArtifactReceipt,
            WriteReceipt {
                directory: staging.path.join("package"),
                receipt: plan.receipt.clone(),
                staging: Some(staging.clone()),
            },
        ));
    }
}

fn receipted(
    requests: Populated<
        (
            Entity,
            &PendingInstall,
            &Plan,
            &Staging,
            Option<&WriteReceiptOutcome>,
            Option<&WorkerTaskFailed<WriteReceiptOutcome>>,
            &OperationState,
        ),
        (
            With<ArtifactReceipt>,
            Or<(
                With<WriteReceiptOutcome>,
                With<WorkerTaskFailed<WriteReceiptOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(
                ArtifactReceipt,
                WriteReceiptOutcome,
                WorkerTaskFailed<WriteReceiptOutcome>,
            )>()
            .insert(ArtifactWritten);
        match (outcome, failed) {
            (Some(WriteReceiptOutcome(Ok(()))), _) => {
                let activation = commands
                    .spawn((
                        Name::new("ACP package activation"),
                        OperationBundle::named("acp.package.activation").running(),
                        OperationRetained,
                        Activation {
                            owner: entity,
                            store: request.store.clone(),
                            name: plan.name.clone(),
                            backup: staging
                                .path
                                .join(format!("previous-{}", uuid::Uuid::new_v4())),
                        },
                        staging.clone(),
                    ))
                    .id();
                commands.entity(entity).insert(Activating(activation));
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
