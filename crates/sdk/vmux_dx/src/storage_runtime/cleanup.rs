use super::Choosing;
use super::Current;
use super::DecideStep;
use super::DepFile;
use super::DepsBuffer;
use super::DepsUsage;
use super::Expanded;
use super::Failed;
use super::IoWriter;
use super::Metadata;
use super::Phase;
use super::Purpose;
use super::PurposeKind;
use super::RequestKind;
use super::Root;
use super::Selected;
use super::queries::Candidates;
use super::queries::DirectoryScans;
use super::queries::Profiles;
use super::queries::Receipts;
use super::queries::Retention;
use crate::execution::Failure;
use crate::policy::Policy;
use crate::storage_runtime::jobs::Capture;
use crate::storage_runtime::jobs::ToolOutput;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use vmux_ecs::Cwd;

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
        (Entity, &super::Captured, &Phase),
        (
            With<super::Request>,
            Without<Failed>,
            Without<super::Complete>,
        ),
    >,
    facts: Query<super::queries::FactRow>,
    retention: Retention,
    candidates: Candidates,
    profiles: Profiles,
    mut commands: Commands,
) {
    for (entity, captured, phase) in &requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_, _, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if !retention.pruning.contains(entity)
            && let Ok(usage) = retention.incremental.get(entity)
        {
            let mut total = usage.0;
            let mut ordered = Vec::new();
            for (row, root, _, metadata, parent, size) in &candidates.increments {
                if root.0 != entity
                    || profiles.active.contains(row)
                    || profiles.active.contains(parent.parent())
                {
                    continue;
                }
                let Ok(profile) = profiles.parents.get(parent.parent()) else {
                    continue;
                };
                if profiles.locks.get(profile.parent()).is_err() {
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
                commands.entity(row).insert(Selected);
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
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    retention: Retention,
    receipts: Receipts,
    mut io: IoWriter,
) {
    for (entity, request, captured, phase) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((checkout, settings, _storage, _)) = facts.get(captured.root) else {
            continue;
        };
        if !retention.choosing.contains(entity) {
            io.commands.entity(entity).insert(Choosing);
            if matches!(request.kind, RequestKind::Finish if request.profile.as_deref() == Some("local"))
                && retention.tagged.contains(entity)
            {
                io.request(
                    Capture {
                        environment: settings.0.clone(),
                        directory: checkout.root.clone(),
                        program: "git".into(),
                        arguments: vec!["rev-parse".into(), "--short=7".into(), "HEAD".into()],
                    },
                    entity,
                    Purpose::new(PurposeKind::Revision),
                );
            } else {
                io.commands.entity(entity).insert(Current(String::new()));
            }
        }
        for (receipt, root, purpose, ToolOutput(output)) in &receipts.output {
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
                        io.fail(entity, Failure::message("Invalid current build revision"));
                    } else {
                        let host_name = settings
                            .0
                            .product(&checkout.root)
                            .map(|product| product.value("VMUX_HOST_NAME").to_owned())
                            .unwrap_or_else(|_| "Vmux".to_owned());
                        io.commands
                            .entity(entity)
                            .insert(Current(format!("{host_name} ({revision}).app")));
                    }
                }
                Err(error) => {
                    io.fail(entity, Failure::message(error.to_string()));
                }
            }
            io.commands.entity(receipt).despawn();
        }
    }
}

fn collect_deps(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    retention: Retention,
    receipts: Receipts,
    mut directories: DirectoryScans,
    mut io: IoWriter,
) {
    for (entity, _request, captured, phase) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let batch_size = directories.batch(entity);
        for (receipt, root, purpose, batch) in &receipts.entries {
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
            if retention.pruning.contains(entity) {
                for (path, metadata) in storage.policy.prunable_deps(&batch.entries) {
                    io.commands.spawn((
                        Selected,
                        DepFile,
                        Root(entity),
                        Cwd(path),
                        Metadata(metadata),
                        ChildOf(*cache),
                    ));
                }
                if let Some(next) = &batch.next {
                    io.request_batch(
                        batch.path.clone(),
                        Some(next.clone()),
                        batch_size,
                        entity,
                        *purpose,
                    );
                }
            } else if let Ok(mut buffer) = directories.deps.get_mut(*cache) {
                for (path, metadata) in &batch.entries {
                    if Policy::is_hashed_artifact(path) {
                        buffer.0.push((path.clone(), metadata.clone()));
                    }
                }
                if let Some(next) = &batch.next {
                    io.request_batch(
                        batch.path.clone(),
                        Some(next.clone()),
                        batch_size,
                        entity,
                        *purpose,
                    );
                } else {
                    let current = retention.deps.get(entity).map(|usage| usage.0).unwrap_or(0);
                    let (stale, remaining) = storage.policy.stale_deps(&buffer.0, current);
                    io.commands.entity(entity).insert(DepsUsage(remaining));
                    for (path, metadata) in stale {
                        io.commands.spawn((
                            Selected,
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
            io.commands.entity(receipt).despawn();
        }
    }
}

fn select_caches(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    retention: Retention,
    candidates: Candidates,
    profiles: Profiles,
    directories: DirectoryScans,
    mut io: IoWriter,
) {
    for (entity, _request, captured, phase) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let batch_size = directories.batch(entity);
        if retention.pruning.contains(entity) {
            for (cache, root, path, parent) in &candidates.caches {
                if root.0 != entity {
                    continue;
                }
                io.commands.entity(cache).insert(Expanded);
                if profiles.locks.get(parent.parent()).is_err() || profiles.active.contains(cache) {
                    continue;
                }
                if profiles.active.contains(parent.parent())
                    && path.0.file_name() != Some(OsStr::new("incremental"))
                {
                    continue;
                }
                if path.0.file_name() == Some(OsStr::new("deps")) {
                    io.request_batch(
                        path.0.clone(),
                        None,
                        batch_size,
                        entity,
                        Purpose::targeted(PurposeKind::CacheEntries, cache),
                    );
                } else {
                    io.commands.entity(cache).insert(Selected);
                }
            }
        } else if retention
            .deps
            .get(entity)
            .is_ok_and(|usage| usage.0 > storage.policy.deps_limit)
        {
            for (cache, root, path, parent) in &candidates.caches {
                if root.0 != entity || path.0.file_name() != Some(OsStr::new("deps")) {
                    continue;
                }
                io.commands.entity(cache).insert(Expanded);
                if profiles.locks.get(parent.parent()).is_err() || profiles.active.contains(cache) {
                    continue;
                }
                io.commands.entity(cache).insert(DepsBuffer::default());
                io.request_batch(
                    path.0.clone(),
                    None,
                    batch_size,
                    entity,
                    Purpose::targeted(PurposeKind::CacheEntries, cache),
                );
            }
        }
    }
}

fn retain_apps(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    retention: Retention,
    candidates: Candidates,
    profiles: Profiles,
    receipts: Receipts,
    mut io: IoWriter,
) {
    for (entity, request, captured, mut phase) in &mut requests {
        if *phase != Phase::Select {
            continue;
        }
        let Ok((_checkout, _settings, storage, _)) = facts.get(captured.root) else {
            continue;
        };
        let Ok(current) = retention.currents.get(entity) else {
            continue;
        };
        if matches!(request.kind, RequestKind::Finish if request.profile.as_deref() == Some("local"))
            && retention.tagged.contains(entity)
        {
            let mut ordered = Vec::new();
            for (artifact, root, name, metadata, parent) in &candidates.artifacts {
                if root.0 != entity {
                    continue;
                }
                let Ok(path) = profiles.paths.get(parent.parent()) else {
                    continue;
                };
                let modified = match metadata.0.modified() {
                    Ok(modified) => modified,
                    Err(error) => {
                        io.fail(entity, Failure::message(error.to_string()));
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
                    io.commands.entity(artifact).insert(Selected);
                }
            }
        }
        if !receipts.pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Removing;
        }
    }
}
