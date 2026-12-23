use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_artifact::http::Get;
use vmux_artifact::package_path::{PackageName, Sha256Digest};
use vmux_artifact::store::Receipt;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};
use vmux_job::{BlockingTaskFailed, JobRequest, JobResult};
use vmux_tool::io::ReadFile;

use super::jobs::{CreateStaging, Exists, FileExistsOutcome, StagingTransfer};
use super::{
    Binary, Checksumming, FileProbe, FileReady, Inspected, Inspecting, Lease, Observed, Plan,
    PreparationPhase, Prepared, ProbeFailure, Ready, ReceiptProbe, RemoveRequest, Request,
    StagingRequested,
};

pub(super) struct InspectPlugin;

impl Plugin for InspectPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (observe, (files, receipts))
                .chain()
                .in_set(PreparationPhase::Observe),
        )
        .add_systems(
            Update,
            (inspect, checksum)
                .chain()
                .in_set(PreparationPhase::Inspect),
        );
    }
}

fn observe(
    requests: Query<
        (Entity, &Request, &Plan, &OperationState),
        (With<Lease>, Without<Inspecting>, Without<Prepared>),
    >,
    mut commands: Commands,
) {
    for (entity, request, plan, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).insert(Inspecting);
        let agent = match PackageName::parse(&request.agent.id) {
            Ok(agent) => agent,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.to_string()))));
                continue;
            }
        };
        commands.spawn((
            ReceiptProbe,
            ChildOf(entity),
            OperationRetained,
            OperationTarget::new(entity),
            Operation::bundle("acp.package.receipt.read")
                .unwrap()
                .running(),
            JobRequest(ReadFile {
                path: request.store.package_dir(&agent).join("vmux-receipt.json"),
                limit: 1024 * 1024,
            }),
        ));
        for expected in &plan.expected {
            commands.spawn((
                FileProbe,
                ChildOf(entity),
                OperationRetained,
                OperationTarget::new(entity),
                Operation::bundle("acp.package.file.observe")
                    .unwrap()
                    .running(),
                Exists {
                    path: request
                        .store
                        .package_dir(&plan.name)
                        .join(expected.as_path()),
                },
            ));
        }
    }
}

type CompletedFileProbes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static FileExistsOutcome>,
        Option<&'static BlockingTaskFailed<FileExistsOutcome>>,
        &'static OperationState,
    ),
    (
        With<FileProbe>,
        Or<(
            With<FileExistsOutcome>,
            With<BlockingTaskFailed<FileExistsOutcome>>,
        )>,
    ),
>;

fn files(requests: CompletedFileProbes, mut commands: Commands) {
    for (entity, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let ready = match (outcome, failed) {
            (Some(FileExistsOutcome(Ok(facts))), _) => facts.0,
            (Some(FileExistsOutcome(Err(error))), _) => {
                commands.entity(entity).insert(ProbeFailure(error.clone()));
                false
            }
            (None, Some(failed)) => {
                commands
                    .entity(entity)
                    .insert(ProbeFailure(failed.error.to_string()));
                false
            }
            (None, None) => continue,
        };
        commands
            .entity(entity)
            .remove::<(FileExistsOutcome, BlockingTaskFailed<FileExistsOutcome>)>()
            .insert((Observed, FileReady(ready), OperationState::Succeeded));
    }
}

fn receipts(
    requests: Query<(Entity, &ChildOf, &JobResult<ReadFile>, &OperationState), With<ReceiptProbe>>,
    parents: Query<&Request>,
    removals: Query<&RemoveRequest>,
    mut commands: Commands,
) {
    for (entity, parent, result, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let expected = match parents.get(parent.parent()) {
            Ok(request) => Some(request.agent.id.as_str()),
            Err(_) => removals
                .get(parent.parent())
                .ok()
                .map(|request| request.name.as_str()),
        };
        if let Ok(Err(error)) | Err(error) = &result.0 {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        }
        if let Ok(Ok(bytes)) = &result.0
            && let Some(bytes) = &bytes.0
            && let Ok(receipt) = serde_json::from_slice::<Receipt>(bytes)
            && Some(receipt.name.as_str()) == expected
        {
            commands.entity(entity).insert(receipt);
        }
        commands
            .entity(entity)
            .remove::<JobResult<ReadFile>>()
            .insert((Observed, OperationState::Succeeded));
    }
}

type InspectionRequests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Request,
        &'static mut Plan,
        &'static OperationState,
        Has<Binary>,
    ),
    (With<Inspecting>, Without<Inspected>, Without<Prepared>),
>;

fn inspect(
    mut requests: InspectionRequests,
    probes: Query<(
        &ChildOf,
        Has<Observed>,
        Option<&Receipt>,
        Option<&FileReady>,
        Option<&ProbeFailure>,
    )>,
    mut commands: Commands,
) {
    for (entity, request, mut plan, state, binary) in &mut requests {
        if *state != OperationState::Running {
            continue;
        }
        let mut pending = false;
        let mut ready = true;
        let mut agent_receipt = None;
        let mut error = None;
        for (parent, observed, receipt, file, failure) in &probes {
            if parent.parent() != entity {
                continue;
            }
            pending |= !observed;
            if let Some(file) = file {
                ready &= file.0;
            }
            if let Some(receipt) = receipt {
                agent_receipt = Some(receipt);
            }
            if let Some(failure) = failure {
                error = Some(failure.0.clone());
            }
        }
        if pending {
            continue;
        }
        commands.entity(entity).insert(Inspected);
        if let Some(error) = error {
            commands
                .entity(entity)
                .insert((OperationState::Failed, Prepared(Err(error))));
            continue;
        }
        plan.launch.package_added = agent_receipt.is_none() || !binary && !ready;
        let installed = ready
            && (!binary
                || agent_receipt.is_some_and(|receipt| {
                    receipt.version == request.agent.version
                        && receipt.source_id == plan.receipt.source_id
                }));
        if installed {
            commands.entity(entity).insert(Ready);
            continue;
        }
        if let Some(url) = &plan.checksum_url {
            commands.entity(entity).insert((
                Checksumming,
                JobRequest(Get {
                    url: url.clone(),
                    limit: 1024 * 1024,
                    authorization: None,
                }),
            ));
        } else if plan.digest.is_some() {
            let transfer = StagingTransfer::default();
            commands.entity(entity).insert((
                transfer.clone(),
                StagingRequested,
                JobRequest(CreateStaging {
                    root: request.store.staging_dir(),
                    transfer,
                }),
            ));
        } else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err(format!(
                    "ACP registry has no SHA-256 digest for {}",
                    request.agent.id
                ))),
            ));
        }
    }
}

fn checksum(
    mut requests: Query<
        (
            Entity,
            &Request,
            &mut Plan,
            &JobResult<Get>,
            &OperationState,
        ),
        With<Checksumming>,
    >,
    mut commands: Commands,
) {
    for (entity, request, mut plan, result, state) in &mut requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Checksumming, JobResult<Get>)>();
        let bytes = match &result.0 {
            Ok(Ok(bytes)) => bytes.0.as_deref(),
            Ok(Err(error)) | Err(error) => {
                commands
                    .entity(entity)
                    .insert((OperationState::Failed, Prepared(Err(error.clone()))));
                continue;
            }
        };
        let text = bytes.and_then(|bytes| std::str::from_utf8(bytes).ok());
        let mut digest = None;
        if let Some(text) = text {
            for line in text.lines() {
                let mut fields = line.split_whitespace();
                let Some(value) = fields.next() else {
                    continue;
                };
                let Some(filename) = fields.next() else {
                    continue;
                };
                if filename.trim_start_matches('*') == plan.filename {
                    digest = Sha256Digest::parse(value).ok();
                    break;
                }
            }
        }
        let Some(digest) = digest else {
            commands.entity(entity).insert((
                OperationState::Failed,
                Prepared(Err(format!("checksum not found for {}", plan.filename))),
            ));
            continue;
        };
        plan.digest = Some(digest);
        let transfer = StagingTransfer::default();
        commands.entity(entity).insert((
            transfer.clone(),
            StagingRequested,
            JobRequest(CreateStaging {
                root: request.store.staging_dir(),
                transfer,
            }),
        ));
    }
}
