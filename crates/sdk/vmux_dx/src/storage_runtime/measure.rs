use super::Cache;
use super::Capacity;
use super::Captured;
use super::DecideStep;
use super::Deps;
use super::DepsUsage;
use super::Failed;
use super::Increment;
use super::Incremental;
use super::IncrementalUsage;
use super::Lock;
use super::Observation;
use super::Opening;
use super::Phase;
use super::Processed;
use super::Profile;
use super::Protected;
use super::Pruning;
use super::Purpose;
use super::PurposeKind;
use super::Received;
use super::Removed;
use super::RequestKind;
use super::Root;
use super::Spec;
use super::StorageIoJob;
use super::Tagged;
use super::Usage;
use crate::execution::Failure;
use crate::process_observation;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::Open;
use crate::storage_runtime::jobs::OpenedFile;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::{OpenOptions, TryLockError};
use std::path::{Path, PathBuf};
use std::str;
use vmux_ecs::{Cwd, JobWake, Ready};

pub(super) struct MeasurePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MeasurePhase {
    Usage,
    Protect,
}

impl bevy_app::Plugin for MeasurePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (MeasurePhase::Usage, MeasurePhase::Protect)
                .chain()
                .in_set(DecideStep::Measure),
        )
        .add_systems(
            Update,
            (processes, collect_usage, usage)
                .chain()
                .in_set(MeasurePhase::Usage),
        )
        .add_systems(
            Update,
            (protect, locks).chain().in_set(MeasurePhase::Protect),
        );
    }
}

fn processes(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, Option<&Observation>),
        super::queries::ActiveRequest,
    >,
    obs_state: Query<
        (
            Has<Ready>,
            Has<process_observation::Drained>,
            Option<&process_observation::Failed>,
        ),
        With<process_observation::Spec>,
    >,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, _, captured, mut phase, observation) in &mut requests {
        if *phase != Phase::Processes {
            continue;
        }
        if let Some(observation) = observation {
            if let Ok((ready, drained, error)) = obs_state.get(observation.0) {
                if let Some(error) = error {
                    commands.entity(entity).insert(Failed(error.0.clone()));
                } else if ready && drained {
                    *phase = Phase::Protection;
                }
            }
            continue;
        }
        let observation = commands
            .spawn((
                process_observation::Spec {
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
    output_receipts: Query<(Entity, &Root, &Purpose, &ToolOutput)>,
    paths: Query<(Entity, &Root, &Cwd, Has<Removed>), Or<(With<Cache>, With<Increment>)>>,
    captures: Query<&Capture>,
    mut commands: Commands,
) {
    for request in &mut requests {
        if *request.phase != Phase::Usage {
            continue;
        }
        let entity = request.entity;
        if facts.get(request.captured.root).is_err() {
            continue;
        }
        let _received = false;
        for (receipt, owner, purpose, output) in &output_receipts {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Usage && purpose.entity.is_none())
            {
                continue;
            }
            let text = match str::from_utf8(&output.0.stdout) {
                Ok(text) => text,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                    commands.entity(receipt).despawn();
                    continue;
                }
            };
            let Ok(capture) = captures.get(receipt) else {
                continue;
            };
            let expected_paths: HashSet<_> = capture
                .arguments
                .iter()
                .skip(1)
                .map(PathBuf::from)
                .collect();
            let mut matched = HashSet::new();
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
                for (row, root, cwd, removed) in &paths {
                    if root.0 != entity
                        || removed
                        || !expected_paths.contains(&cwd.0)
                        || cwd.0 != Path::new(path)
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
                    .insert(Failed(Failure::from("Invalid compile cache size")));
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn usage(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Option<&Capacity>,
            Has<Tagged>,
            Has<Processed>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    paths: Query<
        (
            Entity,
            &Root,
            &Cwd,
            Has<Cache>,
            Has<Incremental>,
            Has<Deps>,
            Option<&Usage>,
            Has<Removed>,
        ),
        Or<(With<Cache>, With<Increment>)>,
    >,
    mut commands: Commands,
) {
    for (entity, request, captured, mut phase, capacity, tagged, processed) in &mut requests {
        if *phase != Phase::Usage {
            continue;
        }
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let (checkout, settings, storage) = (fact.checkout, fact.settings, fact.storage);
        if pending.iter().any(|(root, _)| root.0 == entity) {
            continue;
        }
        let (mut total, mut incremental, mut deps) = (0u64, 0u64, 0u64);
        let mut arguments = vec![OsString::from("-skl")];
        let (mut measured, mut overflow) = (true, false);
        for (_, root, path, cache, is_incremental, is_deps, size, removed) in &paths {
            if root.0 != entity || removed {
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
                .insert(Failed(Failure::from("Compile cache size overflow")));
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
                purpose: Purpose::from(PurposeKind::Usage),
            });
            continue;
        }
        commands.entity(entity).insert((
            Usage(total),
            IncrementalUsage(incremental),
            DepsUsage(deps),
        ));
        if processed {
            *phase = Phase::FinalCapacity;
            continue;
        }
        let low = capacity.is_some_and(|capacity| capacity.0 < storage.policy.minimum);
        match request.kind {
            RequestKind::Report => *phase = Phase::Reporting,
            RequestKind::Clean if tagged => {
                commands.entity(entity).insert(Pruning);
                *phase = Phase::Processes;
            }
            RequestKind::Preflight | RequestKind::Finish if tagged => {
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
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, &Observation),
        super::queries::ActiveRequest,
    >,
    candidates: Query<
        (Entity, &Root, &Cwd),
        Or<(
            With<Profile>,
            With<super::Artifact>,
            With<Cache>,
            With<Increment>,
        )>,
    >,
    obs_uses: Query<
        (&process_observation::Owner, Option<&Name>, Option<&Cwd>),
        Or<(
            With<process_observation::Pid>,
            With<process_observation::Opened>,
        )>,
    >,
    mut commands: Commands,
) {
    for (entity, _, _, mut phase, observation) in &mut requests {
        if *phase != Phase::Protection {
            continue;
        }
        for (candidate, root, path) in &candidates {
            if root.0 != entity {
                continue;
            }
            let text = path.0.to_string_lossy();
            let in_use = obs_uses.iter().any(|(owner, command, opened)| {
                owner.0 == observation.0
                    && (command.is_some_and(|c| c.as_str().contains(text.as_ref()))
                        || opened.is_some_and(|o| o.0.starts_with(&path.0)))
            });
            if in_use {
                commands.entity(candidate).insert(Protected);
            }
        }
        *phase = Phase::Locks;
    }
}

fn locks(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Has<Pruning>,
            Option<&IncrementalUsage>,
            Option<&DepsUsage>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    available: Query<(Entity, &Root, &Cwd), (With<Profile>, Without<Lock>, Without<Opening>)>,
    file_receipts: Query<(Entity, &Root, &Purpose, &OpenedFile)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, _, captured, mut phase, pruning, incremental, deps) in &mut requests {
        if *phase != Phase::Locks {
            continue;
        }
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let storage = fact.storage;
        if !pruning
            && !incremental.is_some_and(|usage| usage.0 > storage.policy.incremental_limit)
            && !deps.is_some_and(|usage| usage.0 > storage.policy.deps_limit)
        {
            *phase = Phase::Select;
            continue;
        }
        let mut planned = false;
        for (profile, root, path) in &available {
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
                purpose: Purpose::from((PurposeKind::Lock, profile)),
            });
        }
        for (receipt, root, purpose, OpenedFile(file)) in &file_receipts {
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
            match vmux_path::ExclusiveFileLock::try_from(file.as_ref()).map(|_| ()) {
                Ok(()) => {
                    commands.entity(*profile).insert(Lock(file.clone()));
                }
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(error)) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::from(error.to_string())));
                }
            }
            commands.entity(receipt).despawn();
        }
        if !planned && !pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Select;
        }
    }
}
