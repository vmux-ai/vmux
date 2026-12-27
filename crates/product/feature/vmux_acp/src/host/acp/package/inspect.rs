use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_job::BlockingTaskFailed;
use vmux_os::installer::http::{Get, GetOutcome};
use vmux_os::installer::package_path::{PackageName, Sha256Digest};
use vmux_os::installer::store::{PackageDir, PackageLayout, Receipt};
use vmux_tool::io::{ReadFile, ReadFileOutcome};

use super::jobs::{CreateStaging, Exists, FileExistsOutcome, StagingTransfer};
use super::{
    Binary, Checksumming, FileProbe, FileReady, Inspected, Inspecting, Lease, Observed,
    PendingInstall, PendingRemoval, Plan, PreparationPhase, Prepared, ProbeFailure, Ready,
    ReceiptProbe, StagingRequested,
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
    requests: Populated<
        (Entity, &PendingInstall, &Plan, &OperationState),
        (With<Lease>, Without<Inspecting>, Without<Prepared>),
    >,
    mut commands: Commands,
) {
    for (entity, request, plan, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        commands.entity(entity).insert(Inspecting);
        let agent = match PackageName::try_from(request.agent.id.as_str()) {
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
            OperationBundle::try_new("acp.package.receipt.read")
                .unwrap()
                .running(),
            ReadFile {
                path: PackageDir::from((&request.store, &agent))
                    .0
                    .join("vmux-receipt.json"),
                limit: 1024 * 1024,
            },
        ));
        for expected in &plan.expected {
            commands.spawn((
                FileProbe,
                ChildOf(entity),
                OperationRetained,
                OperationTarget::new(entity),
                OperationBundle::try_new("acp.package.file.observe")
                    .unwrap()
                    .running(),
                Exists {
                    path: PackageDir::from((&request.store, &plan.name))
                        .0
                        .join(AsRef::<Path>::as_ref(expected)),
                },
            ));
        }
    }
}

fn files(
    requests: Populated<
        (
            Entity,
            Option<&FileExistsOutcome>,
            Option<&BlockingTaskFailed<FileExistsOutcome>>,
            &OperationState,
        ),
        (
            With<FileProbe>,
            Or<(
                With<FileExistsOutcome>,
                With<BlockingTaskFailed<FileExistsOutcome>>,
            )>,
        ),
    >,
    mut commands: Commands,
) {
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
    requests: Populated<
        (
            Entity,
            &ChildOf,
            Option<&ReadFileOutcome>,
            Option<&BlockingTaskFailed<ReadFileOutcome>>,
            &OperationState,
        ),
        (
            With<ReceiptProbe>,
            Or<(
                With<ReadFileOutcome>,
                With<BlockingTaskFailed<ReadFileOutcome>>,
            )>,
        ),
    >,
    parents: Query<&PendingInstall>,
    removals: Query<&PendingRemoval>,
    mut commands: Commands,
) {
    for (entity, parent, outcome, failed, state) in &requests {
        if *state != OperationState::Running {
            continue;
        }
        let expected = match parents.get(parent.parent()) {
            Ok(request) => Some(request.agent.id.as_str()),
            Err(_) => removals
                .get(parent.parent())
                .ok()
                .map(|request| request.name.as_ref()),
        };
        if let Some(ReadFileOutcome(Err(error))) = outcome {
            commands.entity(entity).insert(ProbeFailure(error.clone()));
        } else if let Some(failed) = failed {
            commands
                .entity(entity)
                .insert(ProbeFailure(failed.error.to_string()));
        }
        if let Some(ReadFileOutcome(Ok(bytes))) = outcome
            && let Some(bytes) = &bytes.0
            && let Ok(receipt) = serde_json::from_slice::<Receipt>(bytes)
            && Some(receipt.name.as_ref()) == expected
        {
            commands.entity(entity).insert(receipt);
        }
        commands
            .entity(entity)
            .remove::<(ReadFileOutcome, BlockingTaskFailed<ReadFileOutcome>)>()
            .insert((Observed, OperationState::Succeeded));
    }
}

fn inspect(
    mut requests: Populated<
        (
            Entity,
            &PendingInstall,
            &mut Plan,
            &OperationState,
            Has<Binary>,
        ),
        (With<Inspecting>, Without<Inspected>, Without<Prepared>),
    >,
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
                Get {
                    url: url.clone(),
                    limit: 1024 * 1024,
                    authorization: None,
                },
            ));
        } else if plan.digest.is_some() {
            commands.entity(entity).insert((
                StagingRequested,
                StagingTransfer::default(),
                CreateStaging {
                    root: PackageLayout::from(&request.store).staging_dir,
                },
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
    mut requests: Populated<
        (
            Entity,
            &PendingInstall,
            &mut Plan,
            Option<&GetOutcome>,
            Option<&BlockingTaskFailed<GetOutcome>>,
            &OperationState,
        ),
        (
            With<Checksumming>,
            Or<(With<GetOutcome>, With<BlockingTaskFailed<GetOutcome>>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, request, mut plan, outcome, failed, state) in &mut requests {
        if *state != OperationState::Running {
            continue;
        }
        commands
            .entity(entity)
            .remove::<(Checksumming, GetOutcome, BlockingTaskFailed<GetOutcome>)>();
        let bytes = match (outcome, failed) {
            (Some(GetOutcome(Ok(bytes))), _) => bytes.0.as_deref(),
            (Some(GetOutcome(Err(error))), _) => {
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
                    digest = Sha256Digest::try_from(value).ok();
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
        commands.entity(entity).insert((
            StagingRequested,
            StagingTransfer::default(),
            CreateStaging {
                root: PackageLayout::from(&request.store).staging_dir,
            },
        ));
    }
}
