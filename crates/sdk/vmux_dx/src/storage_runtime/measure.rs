use super::DecideStep;
use super::DepsUsage;
use super::Failed;
use super::IncrementalUsage;
use super::Lock;
use super::Observation;
use super::Opening;
use super::Phase;
use super::Protected;
use super::Pruning;
use super::Purpose;
use super::PurposeKind;
use super::RequestKind;
use super::Root;
use super::StorageIoJob;
use super::Usage;
use super::queries::Metering;
use super::queries::Profiles;
use super::queries::Receipts;
use super::queries::Retention;
use crate::execution::Failure;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::Open;
use crate::storage_runtime::jobs::OpenedFile;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use std::fs::OpenOptions;
use std::path::PathBuf;
use vmux_ecs::JobWake;

pub(super) struct MeasurePlugin;

impl bevy_app::Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (processes, (collect_usage, usage).chain(), protect, locks)
                .chain()
                .in_set(DecideStep::Measure),
        );
    }
}

fn processes(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    observations: Query<&Observation>,
    facts: crate::process_observation::Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, captured, mut phase) in &mut requests {
        if *phase != Phase::Processes {
            continue;
        }
        if let Ok(observation) = observations.get(entity) {
            if let Some(error) = facts.error(observation.0) {
                commands.entity(entity).insert(Failed(error.clone()));
            } else if facts.ready(observation.0) {
                *phase = Phase::Protection;
            }
            continue;
        }
        let observation = commands
            .spawn((
                crate::process_observation::Request {
                    context: captured.root,
                    attempt: captured.attempt,
                },
                Root(entity),
                ChildOf(entity),
            ))
            .id();
        commands.entity(entity).insert(Observation(observation));
        wake.0.wake_by_ref();
    }
}

fn collect_usage(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    metering: Metering,
    captures: Query<&Capture>,
    mut commands: Commands,
) {
    for (entity, _request, captured, phase) in &mut requests {
        if *phase != Phase::Usage {
            continue;
        }
        let Ok((_checkout, _settings, _storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let _received = false;
        for (receipt, owner, purpose, output) in &receipts.output {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Usage && purpose.entity.is_none())
            {
                continue;
            }
            let text = match std::str::from_utf8(&output.0.stdout) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    commands.entity(receipt).despawn();
                    continue;
                }
            };
            let Ok(capture) = captures.get(receipt) else {
                continue;
            };
            let expected_paths: std::collections::HashSet<_> = capture
                .arguments
                .iter()
                .skip(1)
                .map(PathBuf::from)
                .collect();
            let mut matched = std::collections::HashSet::new();
            let mut invalid = false;
            for line in text.lines() {
                let Some((blocks, path)) = line.split_once('\t') else {
                    invalid = true;
                    break;
                };
                let bytes = blocks
                    .parse::<u64>()
                    .ok()
                    .and_then(|blocks| blocks.checked_mul(1024));
                let Some(bytes) = bytes else {
                    invalid = true;
                    break;
                };
                let mut found = false;
                for (row, root, cwd, _, _, _, _) in &metering.paths {
                    if root.0 != entity
                        || metering.removed.contains(row)
                        || !expected_paths.contains(&cwd.0)
                        || cwd.0 != std::path::Path::new(path)
                    {
                        continue;
                    }
                    if !matched.insert(row) {
                        invalid = true;
                        break;
                    }
                    commands.entity(row).insert(Usage(bytes));
                    found = true;
                    break;
                }
                if !found {
                    invalid = true;
                    break;
                }
            }
            let expected = expected_paths.len();
            if invalid || matched.len() != expected {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message("Invalid compile cache size")));
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn usage(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    metering: Metering,
    mut commands: Commands,
) {
    for (entity, request, captured, mut phase) in &mut requests {
        if *phase != Phase::Usage {
            continue;
        }
        let Ok((checkout, settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if receipts.pending.iter().any(|(root, _)| root.0 == entity) {
            continue;
        }
        let (mut total, mut incremental, mut deps) = (0u64, 0u64, 0u64);
        let mut arguments = vec![OsString::from("-skl")];
        let (mut measured, mut overflow) = (true, false);
        for (row, root, path, cache, is_incremental, is_deps, size) in &metering.paths {
            if root.0 != entity || metering.removed.contains(row) {
                continue;
            }
            let Some(size) = size else {
                measured = false;
                let bytes: usize = arguments
                    .iter()
                    .map(|argument| argument.as_encoded_bytes().len() + 1)
                    .sum();
                if bytes + path.0.as_os_str().as_encoded_bytes().len() < 64 * 1024 {
                    arguments.push(path.0.clone().into_os_string());
                }
                continue;
            };
            for (enabled, sum) in [
                (cache, &mut total),
                (is_incremental, &mut incremental),
                (is_deps, &mut deps),
            ] {
                if enabled {
                    let Some(value) = sum.checked_add(size.0) else {
                        overflow = true;
                        break;
                    };
                    *sum = value;
                }
            }
            if overflow {
                break;
            }
        }
        if overflow {
            commands
                .entity(entity)
                .insert(Failed(Failure::message("Compile cache size overflow")));
            continue;
        }
        if !measured {
            commands.queue(StorageIoJob {
                job: Capture {
                    environment: settings.0.clone(),
                    directory: checkout.root.clone(),
                    program: "du".into(),
                    arguments,
                },
                root: entity,
                purpose: Purpose::new(PurposeKind::Usage),
            });
            continue;
        }
        commands.entity(entity).insert((
            Usage(total),
            IncrementalUsage(incremental),
            DepsUsage(deps),
        ));
        if metering.processed.contains(entity) {
            *phase = Phase::FinalCapacity;
            continue;
        }
        let low = metering
            .capacities
            .get(entity)
            .is_ok_and(|capacity| capacity.0 < storage.policy.minimum);
        match request.kind {
            RequestKind::Report => *phase = Phase::Reporting,
            RequestKind::Clean if metering.tagged.contains(entity) => {
                commands.entity(entity).insert(Pruning);
                *phase = Phase::Processes;
            }
            RequestKind::Preflight | RequestKind::Finish if metering.tagged.contains(entity) => {
                if low
                    || matches!(request.kind, RequestKind::Finish)
                        && total > storage.policy.cache_limit
                {
                    commands.entity(entity).insert(Pruning);
                }
                *phase = Phase::Processes;
            }
            _ => *phase = Phase::FinalCapacity,
        }
    }
}

fn protect(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    candidates: Query<
        (Entity, &Root, &vmux_ecs::Cwd),
        Or<(
            With<super::Profile>,
            With<super::Artifact>,
            With<super::Cache>,
            With<super::Increment>,
        )>,
    >,
    observations: Query<&Observation>,
    facts: crate::process_observation::Facts,
    mut commands: Commands,
) {
    for (entity, _, _, mut phase) in &mut requests {
        if *phase != Phase::Protection {
            continue;
        }
        let Ok(observation) = observations.get(entity) else {
            continue;
        };
        for (candidate, root, path) in &candidates {
            if root.0 == entity && facts.uses(observation.0, &path.0) {
                commands.entity(candidate).insert(Protected);
            }
        }
        *phase = Phase::Locks;
    }
}

fn locks(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    retention: Retention,
    facts: Query<super::queries::FactRow>,
    profiles: Profiles,
    receipts: Receipts,
    mut commands: Commands,
) {
    for (entity, _, captured, mut phase) in &mut requests {
        if *phase != Phase::Locks {
            continue;
        }
        let Ok((_, _, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if !retention.pruning.contains(entity)
            && !retention
                .incremental
                .get(entity)
                .is_ok_and(|usage| usage.0 > storage.policy.incremental_limit)
            && !retention
                .deps
                .get(entity)
                .is_ok_and(|usage| usage.0 > storage.policy.deps_limit)
        {
            *phase = Phase::Select;
            continue;
        }
        let mut planned = false;
        for (profile, root, path) in &profiles.available {
            if root.0 != entity {
                continue;
            }
            planned = true;
            let mut options = OpenOptions::new();
            options.create(true).read(true).write(true).truncate(false);
            let _ = crate::platform::NofollowNonblock::from(&mut options);
            commands.entity(profile).insert(Opening);
            commands.queue(StorageIoJob {
                job: Open(path.0.join(".cargo-lock"), options),
                root: entity,
                purpose: Purpose::targeted(PurposeKind::Lock, profile),
            });
        }
        for (receipt, root, purpose, OpenedFile(file)) in &receipts.file {
            if root.0 != entity {
                continue;
            }
            let Some(profile) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Lock)
            else {
                continue;
            };
            match vmux_path::FileLock::try_lock_exclusive(file) {
                Ok(()) => {
                    commands.entity(*profile).insert(Lock(file.clone()));
                }
                Err(std::fs::TryLockError::WouldBlock) => {}
                Err(std::fs::TryLockError::Error(error)) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                }
            }
            commands.entity(receipt).despawn();
        }
        if !planned && !receipts.pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Select;
        }
    }
}
