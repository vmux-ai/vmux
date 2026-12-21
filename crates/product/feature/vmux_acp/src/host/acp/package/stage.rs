use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::activation::Request as Activation;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{JobRequest, JobResult};

use super::{
    Activating, ArtifactReceipt, ArtifactWritten, Downloading, Executables, Executing, Extracting,
    Observed, Plan, PreparationPhase, Prepared, ProbeFailure, Request, StagingRequested, Transfer,
};
use crate::driver::package::{
    CreateStaging, Download, Extract, MakeExecutable, Staging, WriteReceipt,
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

fn staging(
    requests: Query<
        (
            Entity,
            &Plan,
            Option<&Staging>,
            &JobResult<CreateStaging>,
            &OperationState,
        ),
        With<StagingRequested>,
    >,
    mut commands: Commands,
    wake: Option<Res<vmux_ecs::JobWake>>,
) {
    for (entity, plan, staging, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        match &result.0 {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .remove::<(StagingRequested, JobResult<CreateStaging>)>()
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
                continue;
            }
        }
        let Some(staging) = staging else {
            continue;
        };
        commands
            .entity(entity)
            .remove::<(StagingRequested, JobResult<CreateStaging>)>();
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
            JobRequest(Download {
                artifact: vmux_artifact::download::RemoteArtifact::new(
                    plan.url.clone(),
                    digest.clone(),
                ),
                staging: staging.clone(),
                relative: PathBuf::from(&plan.filename),
                progress: sender,
                wake: wake.as_ref().map(|wake| wake.0.clone()),
            }),
        ));
    }
}

fn downloaded(
    requests: Query<
        (
            Entity,
            &Plan,
            &Staging,
            &JobResult<Download>,
            &OperationState,
        ),
        With<Downloading>,
    >,
    mut commands: Commands,
) {
    for (entity, plan, staging, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Downloading, JobResult<Download>)>();
        match &result.0 {
            Ok(Ok(())) => {
                commands.entity(entity).insert((
                    Extracting,
                    JobRequest(Extract {
                        staging: staging.clone(),
                        relative: PathBuf::from(&plan.filename),
                        kind: plan.kind,
                        single_name: plan.command.clone(),
                    }),
                ));
            }
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
            }
        }
    }
}

fn extracted(
    requests: Query<
        (
            Entity,
            &Plan,
            &Staging,
            &JobResult<Extract>,
            &OperationState,
        ),
        With<Extracting>,
    >,
    mut commands: Commands,
) {
    for (entity, plan, staging, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Extracting, JobResult<Extract>)>();
        match &result.0 {
            Ok(Ok(())) => {}
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
                continue;
            }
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
                JobRequest(MakeExecutable {
                    staging: staging.clone(),
                    relative: expected.as_path().to_path_buf(),
                }),
            ));
        }
        commands.entity(entity).insert(Executables);
    }
}

fn executable(
    tasks: Query<(Entity, &JobResult<MakeExecutable>, &OperationState), With<Executing>>,
    mut commands: Commands,
) {
    for (entity, result, state) in &tasks {
        if *state != OperationState::Running {
            continue;
        }
        if let Ok(Err(error)) | Err(error) = &result.0 {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        }
        commands
            .entity(entity)
            .remove::<JobResult<MakeExecutable>>()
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
            JobRequest(WriteReceipt {
                directory: staging.path.join("package"),
                receipt: plan.receipt.clone(),
                staging: Some(staging.clone()),
            }),
        ));
    }
}

fn receipted(
    requests: Query<
        (
            Entity,
            &Request,
            &Plan,
            &Staging,
            &JobResult<WriteReceipt>,
            &OperationState,
        ),
        With<ArtifactReceipt>,
    >,
    mut commands: Commands,
) {
    for (entity, request, plan, staging, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(ArtifactReceipt, JobResult<WriteReceipt>)>()
            .insert(ArtifactWritten);
        match &result.0 {
            Ok(Ok(())) => {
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
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
            }
        }
    }
}
