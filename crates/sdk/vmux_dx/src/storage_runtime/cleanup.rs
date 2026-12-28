use super::Artifact;
use super::Cache;
use super::Captured;
use super::Choosing;
use super::Current;
use super::DecideStep;
use super::DepFile;
use super::DepsBuffer;
use super::DepsUsage;
use super::Expanded;
use super::Failed;
use super::Increment;
use super::IncrementalUsage;
use super::Lock;
use super::Metadata;
use super::Phase;
use super::Profile;
use super::Protected;
use super::Pruning;
use super::Purpose;
use super::PurposeKind;
use super::Received;
use super::RequestKind;
use super::Root;
use super::ScanBatch;
use super::Spec;
use super::StorageIoJob;
use super::StorageRuntimePlugin;
use super::Tagged;
use super::Usage;
use crate::execution::Failure;
use crate::policy::Policy;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::DirectoryBatch;
use crate::storage_runtime::jobs::Io;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use vmux_ecs::Cwd;
use vmux_ecs::Selected;

pub(super) struct CleanupPlugin;

impl bevy_app::Plugin for CleanupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                evict,
                (select, collect_deps, select_caches, retain_apps).chain(),
            )
                .chain()
                .in_set(DecideStep::Cleanup),
        );
    }
}

fn evict(
    requests: Query<
        (
            Entity,
            &Captured,
            &Phase,
            Has<Pruning>,
            Option<&IncrementalUsage>,
        ),
        (With<Spec>, Without<Failed>, Without<super::Complete>),
    >,
    facts: Query<super::queries::FactRow>,
    increments: Query<(Entity, &Root, &Cwd, &Metadata, &ChildOf, &Usage), With<Increment>>,
    nodes: Query<(Option<&ChildOf>, Option<&Lock>, Has<Protected>)>,
    mut commands: Commands,
) {
    for (entity, captured, phase, pruning, incremental) in &requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_, _, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if !pruning && let Some(usage) = incremental {
            let mut total = usage.0;
            let mut ordered = Vec::new();
            for (row, root, _, metadata, parent, size) in &increments {
                if root.0 != entity
                    || nodes.get(row).is_ok_and(|(_, _, active)| active)
                    || nodes
                        .get(parent.parent())
                        .is_ok_and(|(_, _, active)| active)
                {
                    continue;
                }
                let Ok((Some(profile), _, _)) = nodes.get(parent.parent()) else {
                    continue;
                };
                if !nodes
                    .get(profile.parent())
                    .is_ok_and(|(_, lock, _)| lock.is_some())
                {
                    continue;
                }
                match metadata.0.modified() {
                    Ok(modified) => ordered.push((modified, row, size.0)),
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                    }
                }
            }
            ordered.sort_by_key(|(modified, _, _)| *modified);
            for (_, row, size) in ordered {
                if total <= storage.policy.incremental_limit {
                    break;
                }
                commands
                    .entity(row)
                    .insert(Selected::<StorageRuntimePlugin>::new());
                total = total.saturating_sub(size);
            }
            if total > storage.policy.incremental_limit {
                eprintln!(
                    "Build storage: incremental cache exceeds its budget; active caches were kept"
                );
            }
        }
    }
}

fn select(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Has<Choosing>,
            Has<Tagged>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    output_receipts: Query<(Entity, &Root, &Purpose, &ToolOutput)>,
    mut commands: Commands,
) {
    for (entity, request, captured, phase, choosing, tagged) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((checkout, settings, _storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if !choosing {
            commands.entity(entity).insert(Choosing);
            if matches!(request.kind, RequestKind::Finish if request.profile.as_deref() == Some("local"))
                && tagged
            {
                commands.queue(StorageIoJob {
                    job: Capture {
                        environment: settings.0.clone(),
                        directory: checkout.root.clone(),
                        program: "git".into(),
                        arguments: vec!["rev-parse".into(), "--short=7".into(), "HEAD".into()],
                    },
                    root: entity,
                    purpose: Purpose::new(PurposeKind::Revision),
                });
            } else {
                commands.entity(entity).insert(Current(String::new()));
            }
        }
        for (receipt, root, purpose, ToolOutput(output)) in &output_receipts {
            if root.0 != entity
                || !(purpose.kind == PurposeKind::Revision && purpose.entity.is_none())
            {
                continue;
            }

            match std::str::from_utf8(&output.stdout) {
                Ok(text) => {
                    let revision = text.trim();
                    if revision.len() != 7
                        || !revision
                            .bytes()
                            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                    {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid current build revision")));
                    } else {
                        let host_name = settings
                            .0
                            .product(&checkout.root)
                            .map(|product| product.value("VMUX_HOST_NAME").to_owned())
                            .unwrap_or_else(|_| "Vmux".to_owned());
                        commands
                            .entity(entity)
                            .insert(Current(format!("{host_name} ({revision}).app")));
                    }
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                }
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn collect_deps(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Has<Pruning>,
            Option<&DepsUsage>,
            Option<&ScanBatch>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    entries_receipts: Query<(Entity, &Root, &Purpose, &DirectoryBatch)>,
    mut deps: Query<&mut DepsBuffer>,
    mut commands: Commands,
) {
    for (entity, _request, captured, phase, pruning, deps_usage, batch) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let batch_size = batch
            .map(|batch| batch.0)
            .unwrap_or(super::jobs::DEFAULT_DIRECTORY_BATCH);
        for (receipt, root, purpose, batch) in &entries_receipts {
            if root.0 != entity {
                continue;
            }
            let Some(cache) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::CacheEntries)
            else {
                continue;
            };
            if pruning {
                for (path, metadata) in storage.policy.prunable_deps(&batch.entries) {
                    commands.spawn((
                        Selected::<StorageRuntimePlugin>::new(),
                        DepFile,
                        Root(entity),
                        Cwd(path),
                        Metadata(metadata),
                        ChildOf(*cache),
                    ));
                }
                if let Some(next) = &batch.next {
                    commands.queue(StorageIoJob {
                        job: super::jobs::ReadDirectoryBatch {
                            path: batch.path.clone(),
                            cursor: Some(next.clone()),
                            batch: batch_size,
                        },
                        root: entity,
                        purpose: *purpose,
                    });
                }
            } else if let Ok(mut buffer) = deps.get_mut(*cache) {
                for (path, metadata) in &batch.entries {
                    if Policy::is_hashed_artifact(path) {
                        buffer.0.push((path.clone(), metadata.clone()));
                    }
                }
                if let Some(next) = &batch.next {
                    commands.queue(StorageIoJob {
                        job: super::jobs::ReadDirectoryBatch {
                            path: batch.path.clone(),
                            cursor: Some(next.clone()),
                            batch: batch_size,
                        },
                        root: entity,
                        purpose: *purpose,
                    });
                } else {
                    let current = deps_usage.map(|usage| usage.0).unwrap_or(0);
                    let (stale, remaining) = storage.policy.stale_deps(&buffer.0, current);
                    commands.entity(entity).insert(DepsUsage(remaining));
                    for (path, metadata) in stale {
                        commands.spawn((
                            Selected::<StorageRuntimePlugin>::new(),
                            DepFile,
                            Root(entity),
                            Cwd(path),
                            Metadata(metadata),
                            ChildOf(*cache),
                        ));
                    }
                    buffer.0.clear();
                }
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn select_caches(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Has<Pruning>,
            Option<&DepsUsage>,
            Option<&ScanBatch>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    caches: Query<(Entity, &Root, &Cwd, &ChildOf), (With<Cache>, Without<Expanded>)>,
    nodes: Query<(Option<&Lock>, Has<Protected>)>,
    mut commands: Commands,
) {
    for (entity, _request, captured, phase, pruning, deps_usage, batch) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let batch_size = batch
            .map(|batch| batch.0)
            .unwrap_or(super::jobs::DEFAULT_DIRECTORY_BATCH);
        if pruning {
            for (cache, root, path, parent) in &caches {
                if root.0 != entity {
                    continue;
                }
                commands.entity(cache).insert(Expanded);
                if !nodes
                    .get(parent.parent())
                    .is_ok_and(|(lock, _)| lock.is_some())
                    || nodes.get(cache).is_ok_and(|(_, active)| active)
                {
                    continue;
                }
                if nodes.get(parent.parent()).is_ok_and(|(_, active)| active)
                    && path.0.file_name() != Some(OsStr::new("incremental"))
                {
                    continue;
                }
                if path.0.file_name() == Some(OsStr::new("deps")) {
                    commands.queue(StorageIoJob {
                        job: super::jobs::ReadDirectoryBatch {
                            path: path.0.clone(),
                            cursor: None,
                            batch: batch_size,
                        },
                        root: entity,
                        purpose: Purpose::targeted(PurposeKind::CacheEntries, cache),
                    });
                } else {
                    commands
                        .entity(cache)
                        .insert(Selected::<StorageRuntimePlugin>::new());
                }
            }
        } else if deps_usage.is_some_and(|usage| usage.0 > storage.policy.deps_limit) {
            for (cache, root, path, parent) in &caches {
                if root.0 != entity || path.0.file_name() != Some(OsStr::new("deps")) {
                    continue;
                }
                commands.entity(cache).insert(Expanded);
                if !nodes
                    .get(parent.parent())
                    .is_ok_and(|(lock, _)| lock.is_some())
                    || nodes.get(cache).is_ok_and(|(_, active)| active)
                {
                    continue;
                }
                commands.entity(cache).insert(DepsBuffer::default());
                commands.queue(StorageIoJob {
                    job: super::jobs::ReadDirectoryBatch {
                        path: path.0.clone(),
                        cursor: None,
                        batch: batch_size,
                    },
                    root: entity,
                    purpose: Purpose::targeted(PurposeKind::CacheEntries, cache),
                });
            }
        }
    }
}

fn retain_apps(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, &Current, Has<Tagged>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    artifacts: Query<(Entity, &Root, &Name, &Metadata, &ChildOf), With<Artifact>>,
    profile_paths: Query<&Cwd, With<Profile>>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, request, captured, mut phase, current, tagged) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if matches!(request.kind, RequestKind::Finish if request.profile.as_deref() == Some("local"))
            && tagged
        {
            let mut ordered = Vec::new();
            for (artifact, root, name, metadata, parent) in &artifacts {
                if root.0 != entity {
                    continue;
                }
                let Ok(path) = profile_paths.get(parent.parent()) else {
                    continue;
                };
                let modified = match metadata.0.modified() {
                    Ok(modified) => modified,
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
                ordered.push((
                    modified,
                    path.0.clone(),
                    artifact,
                    name.as_str() == current.0,
                ));
            }
            ordered.sort_by_key(|(modified, _, _, _)| std::cmp::Reverse(*modified));
            let mut retained = std::collections::HashSet::new();
            for (_, _, artifact, is_current) in &ordered {
                if *is_current {
                    retained.insert(*artifact);
                }
            }
            let mut counts = std::collections::HashMap::new();
            for (_, profile, _, is_current) in &ordered {
                if *is_current {
                    *counts.entry(profile.clone()).or_insert(0usize) += 1;
                }
            }
            for (_, profile, artifact, is_current) in &ordered {
                let count = counts.entry(profile.clone()).or_insert(0usize);
                if *is_current {
                    continue;
                }
                if *count < storage.policy.local_keep && retained.insert(*artifact) {
                    *count += 1;
                }
            }
            for (_, _, artifact, _) in ordered {
                if !retained.contains(&artifact) {
                    commands
                        .entity(artifact)
                        .insert(Selected::<StorageRuntimePlugin>::new());
                }
            }
        }
        if !pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Removing;
        }
    }
}
