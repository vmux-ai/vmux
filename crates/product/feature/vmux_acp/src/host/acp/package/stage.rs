use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::activation::Request as Activation;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;

use super::jobs::{
    CreateStagingOutcome, Download, DownloadOutcome, Extract, ExtractOutcome, MakeExecutable,
    MakeExecutableOutcome, Staging, WriteReceipt, WriteReceiptOutcome,
};
use super::{
    Activating, ArtifactReceipt, ArtifactWritten, Downloading, Executables, Executing, Extracting,
    Observed, Plan, PreparationPhase, Prepared, ProbeFailure, Request, StagingRequested, Transfer,
};

pub(super) struct StagePlugin;

impl Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                staging, downloaded, extracted, executable, receipt, receipted,
            )
                .chain()
                .in_set(PreparationPhase::Stage),
        );
    }
}

type StagingRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Plan,
        Option<&'static Staging>,
        Option<&'static CreateStagingOutcome>,
        Option<&'static BlockingTaskFailed<CreateStagingOutcome>>,
        &'static OperationState,
    ),
    (
        With<StagingRequested>,
        Or<(
            With<CreateStagingOutcome>,
            With<BlockingTaskFailed<CreateStagingOutcome>>,
        )>,
    ),
>;

fn staging(
    requests: StagingRequests<'_, '_>,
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
                        BlockingTaskFailed<CreateStagingOutcome>,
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
                        BlockingTaskFailed<CreateStagingOutcome>,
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
            BlockingTaskFailed<CreateStagingOutcome>,
        )>();
        let Some(digest) = &plan.digest else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err("ACP package checksum is unavailable".into())),
            ));
            continue;
        };
        let (sender, receiver) = crossbeam_channel::bounded(64);
        commands.entity(entity).insert((
            staging.clone(),
            Transfer(receiver),
            Downloading,
            Download {
                artifact: vmux_artifact::download::RemoteArtifact::new(
                    plan.url.clone(),
                    digest.clone(),
                ),
                staging: staging.clone(),
                relative: PathBuf::from(&plan.filename),
                progress: sender,
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            },
        ));
    }
}

type DownloadedRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Plan,
        &'static Staging,
        Option<&'static DownloadOutcome>,
        Option<&'static BlockingTaskFailed<DownloadOutcome>>,
        &'static OperationState,
    ),
    (
        With<Downloading>,
        Or<(
            With<DownloadOutcome>,
            With<BlockingTaskFailed<DownloadOutcome>>,
        )>,
    ),
>;

fn downloaded(requests: DownloadedRequests<'_, '_>, mut commands: Commands) {
    for (entity, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Downloading,
            DownloadOutcome,
            BlockingTaskFailed<DownloadOutcome>,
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

type ExtractedRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Plan,
        &'static Staging,
        Option<&'static ExtractOutcome>,
        Option<&'static BlockingTaskFailed<ExtractOutcome>>,
        &'static OperationState,
    ),
    (
        With<Extracting>,
        Or<(
            With<ExtractOutcome>,
            With<BlockingTaskFailed<ExtractOutcome>>,
        )>,
    ),
>;

fn extracted(requests: ExtractedRequests<'_, '_>, mut commands: Commands) {
    for (entity, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).remove::<(
            Extracting,
            ExtractOutcome,
            BlockingTaskFailed<ExtractOutcome>,
        )>();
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
                Operation::bundle("acp.package.executable")
                    .unwrap()
                    .running(),
                MakeExecutable {
                    staging: staging.clone(),
                    relative: expected.as_path().to_path_buf(),
                },
            ));
        }
        commands.entity(entity).insert(Executables);
    }
}

type ExecutableTasks<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static MakeExecutableOutcome>,
        Option<&'static BlockingTaskFailed<MakeExecutableOutcome>>,
        &'static OperationState,
    ),
    (
        With<Executing>,
        Or<(
            With<MakeExecutableOutcome>,
            With<BlockingTaskFailed<MakeExecutableOutcome>>,
        )>,
    ),
>;

fn executable(tasks: ExecutableTasks<'_, '_>, mut commands: Commands) {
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
                BlockingTaskFailed<MakeExecutableOutcome>,
            )>()
            .insert((Observed, OperationState::Succeeded));
    }
}

fn receipt(
    requests: Query<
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

type ReceiptedRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static Plan,
        &'static Staging,
        Option<&'static WriteReceiptOutcome>,
        Option<&'static BlockingTaskFailed<WriteReceiptOutcome>>,
        &'static OperationState,
    ),
    (
        With<ArtifactReceipt>,
        Or<(
            With<WriteReceiptOutcome>,
            With<BlockingTaskFailed<WriteReceiptOutcome>>,
        )>,
    ),
>;

fn receipted(requests: ReceiptedRequests<'_, '_>, mut commands: Commands) {
    for (entity, request, plan, staging, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(
                ArtifactReceipt,
                WriteReceiptOutcome,
                BlockingTaskFailed<WriteReceiptOutcome>,
            )>()
            .insert(ArtifactWritten);
        match (outcome, failed) {
            (Some(WriteReceiptOutcome(Ok(()))), _) => {
                let activation = commands
                    .spawn((
                        Name::new("ACP package activation"),
                        Operation::bundle("acp.package.activation")
                            .unwrap()
                            .running(),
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
