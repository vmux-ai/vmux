use super::{
    Artifact, Cache, Candidate, Captured, Deps, Expanded, Failed, Increment, Incremental, Metadata,
    Missing, Phase, Profile, Purpose, PurposeKind, Received, RequestKind, Root, ScanBatch, Search,
    Spec, StorageIoJob, Tagged, Usage,
};
use crate::execution::Failure;
use crate::product::ProductMetadata;
use crate::storage_runtime::jobs::{
    DirectoryBatch, FileBytes, Inspect, Io, PathMetadata, ReadFile,
};
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use std::str;
use vmux_ecs::Cwd;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DiscoveryPhase {
    Scan,
    Collect,
}

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (DiscoveryPhase::Scan, DiscoveryPhase::Collect)
                .chain()
                .in_set(super::DecideStep::Discover),
        )
        .add_systems(
            Update,
            (directory, scan_roots, scan_profiles)
                .chain()
                .in_set(DiscoveryPhase::Scan),
        )
        .add_systems(
            Update,
            (scan_caches, collect_caches)
                .chain()
                .in_set(DiscoveryPhase::Collect),
        );
    }
}

fn directory(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    metadata_receipts: Query<(Entity, &Root, &Purpose, &PathMetadata)>,
    bytes_receipts: Query<(Entity, &Root, &Purpose, &FileBytes)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for row in &mut requests {
        let Ok(fact) = facts.get(row.captured.root) else {
            continue;
        };
        let (entity, request, captured, checkout, mut phase) =
            (row.entity, row.spec, row.captured, fact.checkout, row.phase);
        match *phase {
            Phase::Tag => {
                let mut received = false;
                for (receipt, root, purpose, PathMetadata(metadata)) in &metadata_receipts {
                    if root.0 != entity
                        || !(purpose.kind == PurposeKind::Tag && purpose.entity.is_none())
                    {
                        continue;
                    }
                    received = true;
                    if metadata.as_ref().is_some_and(|metadata| metadata.is_file()) {
                        commands.queue(StorageIoJob {
                            job: ReadFile(checkout.target.join("CACHEDIR.TAG")),
                            root: entity,
                            purpose: Purpose::from(PurposeKind::Tag),
                        });
                        *phase = Phase::TagRead;
                    } else {
                        if matches!(
                            request.kind,
                            RequestKind::Preflight | RequestKind::Clean | RequestKind::Finish
                        ) {
                            commands.write_message(crate::tui::Notice::from((
                                Some(captured.root),
                                "Build storage: no Cargo cache tag; cache deletion skipped",
                            )));
                        }
                        *phase = Phase::Roots;
                    }
                    commands.entity(receipt).despawn();
                }
                if !received && !pending.iter().any(|(root, _)| root.0 == entity) {
                    commands.queue(StorageIoJob {
                        job: Inspect(checkout.target.join("CACHEDIR.TAG")),
                        root: entity,
                        purpose: Purpose::from(PurposeKind::Tag),
                    });
                }
            }
            Phase::TagRead => {
                for (receipt, root, purpose, FileBytes(bytes)) in &bytes_receipts {
                    if root.0 != entity
                        || !(purpose.kind == PurposeKind::Tag && purpose.entity.is_none())
                    {
                        continue;
                    }
                    match str::from_utf8(bytes) {
                        Ok(text)
                            if text.contains("Signature: 8a477f597d28d172789f06886806bc55") =>
                        {
                            commands.entity(entity).insert(Tagged);
                        }
                        Ok(_) => {
                            if matches!(
                                request.kind,
                                RequestKind::Preflight | RequestKind::Clean | RequestKind::Finish
                            ) {
                                commands.write_message(crate::tui::Notice::from((
                                    Some(captured.root),
                                    "Build storage: no Cargo cache tag; cache deletion skipped",
                                )));
                            }
                        }
                        Err(error) => {
                            commands
                                .entity(entity)
                                .insert(Failed(Failure::from(error.to_string())));
                        }
                    }
                    commands.entity(receipt).despawn();
                    *phase = Phase::Roots;
                }
            }
            _ => {}
        }
    }
}

fn scan_roots(
    mut requests: Query<
        (
            Entity,
            &Spec,
            &Captured,
            &mut Phase,
            Has<Missing>,
            Option<&ScanBatch>,
        ),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    entries_receipts: Query<(Entity, &Root, &Purpose, &DirectoryBatch)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    searches: Query<(Entity, &Root, &Cwd), (With<Search>, Without<Expanded>)>,
    mut commands: Commands,
) {
    for (entity, _request, captured, mut phase, is_missing, batch) in &mut requests {
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let checkout = fact.checkout;
        if *phase != Phase::Roots {
            continue;
        }
        if is_missing {
            commands.entity(entity).insert(Usage(0));
            *phase = Phase::Usage;
            continue;
        }
        let batch_size = batch
            .map(|batch| batch.0)
            .unwrap_or(super::jobs::DEFAULT_DIRECTORY_BATCH);
        let mut received = false;
        for (receipt, root, purpose, batch) in &entries_receipts {
            if root.0 != entity || !(purpose.kind == PurposeKind::Roots && purpose.entity.is_none())
            {
                continue;
            }
            received = true;
            for (path, metadata) in &batch.entries {
                if metadata.is_dir()
                    && let Some(file_name) = path.file_name()
                {
                    commands.spawn((
                        Search,
                        Root(entity),
                        Cwd(path.clone()),
                        Name::new(file_name.to_string_lossy().into_owned()),
                        Metadata(metadata.clone()),
                        ChildOf(entity),
                    ));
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
                    purpose: Purpose::from(PurposeKind::Roots),
                });
            } else {
                *phase = Phase::Profiles;
            }
            commands.entity(receipt).despawn();
        }
        if !received
            && !pending.iter().any(|(root, _)| root.0 == entity)
            && !searches.iter().any(|(_, root, _)| root.0 == entity)
        {
            commands.spawn((
                Search,
                Root(entity),
                Cwd(checkout.target.clone()),
                ChildOf(entity),
            ));
            commands.queue(StorageIoJob {
                job: super::jobs::ReadDirectoryBatch {
                    path: checkout.target.clone(),
                    cursor: None,
                    batch: batch_size,
                },
                root: entity,
                purpose: Purpose::from(PurposeKind::Roots),
            });
        }
    }
}

fn scan_profiles(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    metadata_receipts: Query<(Entity, &Root, &Purpose, &PathMetadata)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    searches: Query<(Entity, &Root, &Cwd), (With<Search>, Without<Expanded>)>,
    mut commands: Commands,
) {
    for row in &mut requests {
        if facts.get(row.captured.root).is_err() {
            continue;
        }
        let (entity, mut phase) = (row.entity, row.phase);
        if *phase == Phase::Profiles {
            let mut planned = false;
            for (search, root, path) in &searches {
                if root.0 != entity {
                    continue;
                }
                planned = true;
                for name in ["debug", "release", "cef-helper"] {
                    let path = path.0.join(name);
                    let candidate = commands
                        .spawn((
                            Candidate,
                            Root(entity),
                            Cwd(path.clone()),
                            Name::new(name),
                            ChildOf(search),
                        ))
                        .id();
                    commands.queue(StorageIoJob {
                        job: Inspect(path),
                        root: entity,
                        purpose: Purpose::from((PurposeKind::Profiles, candidate)),
                    });
                }
                commands.entity(search).insert(Expanded);
            }
            for (receipt, root, purpose, PathMetadata(metadata)) in &metadata_receipts {
                if root.0 != entity {
                    continue;
                }
                let Some(candidate) = purpose
                    .entity
                    .as_ref()
                    .filter(|_| purpose.kind == PurposeKind::Profiles)
                else {
                    continue;
                };
                match metadata {
                    Some(metadata) if metadata.is_dir() => {
                        commands
                            .entity(*candidate)
                            .insert((Profile, Metadata(metadata.clone())))
                            .remove::<Candidate>();
                    }
                    _ => {
                        commands.entity(*candidate).despawn();
                    }
                }
                commands.entity(receipt).despawn();
            }
            if !planned && !pending.iter().any(|(root, _)| root.0 == entity) {
                *phase = Phase::Caches;
            }
        }
    }
}

fn scan_caches(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, Option<&ScanBatch>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    metadata_receipts: Query<(Entity, &Root, &Purpose, &PathMetadata)>,
    profiles: Query<(Entity, &Root, &Cwd), (With<Profile>, Without<Expanded>)>,
    paths: Query<&Cwd>,
    mut commands: Commands,
) {
    for (entity, _request, captured, phase, batch) in &mut requests {
        if facts.get(captured.root).is_err() {
            continue;
        }
        if *phase != Phase::Caches {
            continue;
        }
        let batch_size = batch
            .map(|batch| batch.0)
            .unwrap_or(super::jobs::DEFAULT_DIRECTORY_BATCH);

        let mut _planned = false;
        for (profile, root, path) in &profiles {
            if root.0 != entity {
                continue;
            }
            _planned = true;
            for name in [".fingerprint", "deps", "build", "incremental", "examples"] {
                let path = path.0.join(name);
                let candidate = commands
                    .spawn((
                        Candidate,
                        Root(entity),
                        Cwd(path.clone()),
                        Name::new(name),
                        ChildOf(profile),
                    ))
                    .id();
                commands.queue(StorageIoJob {
                    job: Inspect(path),
                    root: entity,
                    purpose: Purpose::from((PurposeKind::Caches, candidate)),
                });
            }
            if path.0.file_name() == Some(OsStr::new("release")) {
                commands.queue(StorageIoJob {
                    job: super::jobs::ReadDirectoryBatch {
                        path: path.0.clone(),
                        cursor: None,
                        batch: batch_size,
                    },
                    root: entity,
                    purpose: Purpose::from((PurposeKind::CacheEntries, profile)),
                });
            }
            commands.entity(profile).insert(Expanded);
        }
        for (receipt, root, purpose, PathMetadata(metadata)) in &metadata_receipts {
            if root.0 != entity {
                continue;
            }
            let Some(candidate) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Caches)
            else {
                continue;
            };

            match metadata {
                Some(metadata) if metadata.is_dir() => {
                    commands
                        .entity(*candidate)
                        .insert((Cache, Metadata(metadata.clone())))
                        .remove::<Candidate>();
                    if let Ok(path) = paths.get(*candidate) {
                        if path.0.file_name() == Some(OsStr::new("incremental")) {
                            commands.entity(*candidate).insert(Incremental);
                            commands.queue(StorageIoJob {
                                job: super::jobs::ReadDirectoryBatch {
                                    path: path.0.clone(),
                                    cursor: None,
                                    batch: batch_size,
                                },
                                root: entity,
                                purpose: Purpose::from((PurposeKind::Increments, *candidate)),
                            });
                        } else if path.0.file_name() == Some(OsStr::new("deps")) {
                            commands.entity(*candidate).insert(Deps);
                        }
                    }
                }
                _ => {
                    commands.entity(*candidate).despawn();
                }
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn collect_caches(
    mut requests: Query<
        (Entity, &Spec, &Captured, &mut Phase, Option<&ScanBatch>),
        super::queries::ActiveRequest,
    >,
    facts: Query<super::queries::FactRow>,
    entries_receipts: Query<(Entity, &Root, &Purpose, &DirectoryBatch)>,
    pending: Query<(&Root, &Purpose), (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, _request, captured, mut phase, batch) in &mut requests {
        let Ok(fact) = facts.get(captured.root) else {
            continue;
        };
        let (checkout, settings) = (fact.checkout, fact.settings);
        let host_name = ProductMetadata::try_from((&settings.0, &checkout.root))
            .map(|product| product["VMUX_HOST_NAME"].to_owned())
            .unwrap_or_else(|_| "Vmux".to_owned());
        let bundle_prefix = format!("{host_name} (");
        if *phase != Phase::Caches {
            continue;
        }
        let batch_size = batch
            .map(|batch| batch.0)
            .unwrap_or(super::jobs::DEFAULT_DIRECTORY_BATCH);
        let mut continued = false;
        for (receipt, root, purpose, batch) in &entries_receipts {
            if root.0 != entity {
                continue;
            }
            match purpose {
                Purpose {
                    kind: PurposeKind::Increments,
                    entity: Some(cache),
                } => {
                    for (path, metadata) in &batch.entries {
                        if !metadata.is_dir() {
                            continue;
                        }
                        commands.spawn((
                            Increment,
                            Root(entity),
                            Cwd(path.clone()),
                            Metadata(metadata.clone()),
                            ChildOf(*cache),
                        ));
                    }
                }
                Purpose {
                    kind: PurposeKind::CacheEntries,
                    entity: Some(profile),
                } => {
                    for (path, metadata) in &batch.entries {
                        if !metadata.is_dir() {
                            continue;
                        }
                        let Some(name) = path.file_name().and_then(OsStr::to_str) else {
                            continue;
                        };
                        let Some(revision) = name
                            .strip_prefix(&bundle_prefix)
                            .and_then(|name| name.strip_suffix(").app"))
                        else {
                            continue;
                        };
                        if !(7..=40).contains(&revision.len())
                            || !revision
                                .bytes()
                                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                        {
                            continue;
                        }
                        commands.spawn((
                            Artifact,
                            Root(entity),
                            Cwd(path.clone()),
                            Name::new(name.to_owned()),
                            Metadata(metadata.clone()),
                            ChildOf(*profile),
                        ));
                    }
                }
                _ => continue,
            }
            if let Some(next) = &batch.next {
                continued = true;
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
            commands.entity(receipt).despawn();
        }

        if !continued && !pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Usage;
        }
    }
}
