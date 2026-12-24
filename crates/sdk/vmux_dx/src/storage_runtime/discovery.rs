use super::Artifact;
use super::Cache;
use super::Candidate;
use super::Deps;
use super::Expanded;
use super::Increment;
use super::Incremental;
use super::IoWriter;
use super::Metadata;
use super::Phase;
use super::Profile;
use super::Purpose;
use super::PurposeKind;
use super::RequestKind;
use super::Root;
use super::Search;
use super::Tagged;
use super::Usage;
use super::queries::DirectoryScans;
use super::queries::Receipts;
use super::queries::Scan;
use crate::execution::Failure;
use crate::storage_runtime::jobs::FileBytes;
use crate::storage_runtime::jobs::Inspect;
use crate::storage_runtime::jobs::PathMetadata;
use crate::storage_runtime::jobs::ReadFile;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsStr;
use vmux_ecs::Cwd;

pub(super) struct DiscoveryPlugin;

impl bevy_app::Plugin for DiscoveryPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                directory,
                scan_roots,
                scan_profiles,
                scan_caches,
                collect_caches,
            )
                .chain()
                .in_set(super::DecideStep::Discover),
        );
    }
}

fn directory(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    mut io: IoWriter,
) {
    for (entity, request, captured, mut phase) in &mut requests {
        let Ok((checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        match *phase {
            Phase::Tag => {
                let mut received = false;
                for (receipt, root, purpose, PathMetadata(metadata)) in &receipts.metadata {
                    if root.0 != entity
                        || !(purpose.kind == PurposeKind::Tag && purpose.entity.is_none())
                    {
                        continue;
                    }
                    received = true;
                    if metadata.as_ref().is_some_and(|metadata| metadata.is_file()) {
                        io.request(
                            ReadFile(checkout.target.join("CACHEDIR.TAG")),
                            entity,
                            Purpose::new(PurposeKind::Tag),
                        );
                        *phase = Phase::TagRead;
                    } else {
                        if matches!(
                            request.kind,
                            RequestKind::Preflight | RequestKind::Clean | RequestKind::Finish
                        ) {
                            io.notice(
                                captured.root,
                                crate::tui::NoticeTone::Stdout,
                                "Build storage: no Cargo cache tag; cache deletion skipped".into(),
                            );
                        }
                        *phase = Phase::Roots;
                    }
                    io.commands.entity(receipt).despawn();
                }
                if !received && !receipts.pending.iter().any(|(root, _)| root.0 == entity) {
                    io.request(
                        Inspect(checkout.target.join("CACHEDIR.TAG")),
                        entity,
                        Purpose::new(PurposeKind::Tag),
                    );
                }
            }
            Phase::TagRead => {
                for (receipt, root, purpose, FileBytes(bytes)) in &receipts.bytes {
                    if root.0 != entity
                        || !(purpose.kind == PurposeKind::Tag && purpose.entity.is_none())
                    {
                        continue;
                    }
                    match std::str::from_utf8(bytes) {
                        Ok(text)
                            if text.contains("Signature: 8a477f597d28d172789f06886806bc55") =>
                        {
                            io.commands.entity(entity).insert(Tagged);
                        }
                        Ok(_) => {
                            if matches!(
                                request.kind,
                                RequestKind::Preflight | RequestKind::Clean | RequestKind::Finish
                            ) {
                                io.notice(
                                    captured.root,
                                    crate::tui::NoticeTone::Stdout,
                                    "Build storage: no Cargo cache tag; cache deletion skipped"
                                        .into(),
                                );
                            }
                        }
                        Err(error) => {
                            io.fail(entity, Failure::message(error.to_string()));
                        }
                    }
                    io.commands.entity(receipt).despawn();
                    *phase = Phase::Roots;
                }
            }
            _ => {}
        }
    }
}

fn scan_roots(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    scan: Scan,
    directories: DirectoryScans,
    mut io: IoWriter,
) {
    for (entity, _request, captured, mut phase) in &mut requests {
        let Ok((checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        if *phase != Phase::Roots {
            continue;
        }
        if scan.missing.contains(entity) {
            io.commands.entity(entity).insert(Usage(0));
            *phase = Phase::Usage;
            continue;
        }
        let batch_size = directories.batch(entity);
        let mut received = false;
        for (receipt, root, purpose, batch) in &receipts.entries {
            if root.0 != entity || !(purpose.kind == PurposeKind::Roots && purpose.entity.is_none())
            {
                continue;
            }
            received = true;
            for (path, metadata) in &batch.entries {
                if metadata.is_dir()
                    && let Some(file_name) = path.file_name()
                {
                    io.commands.spawn((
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
                io.request_batch(
                    batch.path.clone(),
                    Some(next.clone()),
                    batch_size,
                    entity,
                    Purpose::new(PurposeKind::Roots),
                );
            } else {
                *phase = Phase::Profiles;
            }
            io.commands.entity(receipt).despawn();
        }
        if !received
            && !receipts.pending.iter().any(|(root, _)| root.0 == entity)
            && !scan.searches.iter().any(|(_, root, _)| root.0 == entity)
        {
            io.commands.spawn((
                Search,
                Root(entity),
                Cwd(checkout.target.clone()),
                ChildOf(entity),
            ));
            io.request_batch(
                checkout.target.clone(),
                None,
                batch_size,
                entity,
                Purpose::new(PurposeKind::Roots),
            );
        }
    }
}

fn scan_profiles(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    scan: Scan,
    mut io: IoWriter,
) {
    for (entity, _request, captured, mut phase) in &mut requests {
        let Ok((_checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        if *phase == Phase::Profiles {
            let mut planned = false;
            for (search, root, path) in &scan.searches {
                if root.0 != entity {
                    continue;
                }
                planned = true;
                for name in ["debug", "release", "cef-helper"] {
                    let path = path.0.join(name);
                    let candidate = io
                        .commands
                        .spawn((
                            Candidate,
                            Root(entity),
                            Cwd(path.clone()),
                            Name::new(name),
                            ChildOf(search),
                        ))
                        .id();
                    io.request(
                        Inspect(path),
                        entity,
                        Purpose::targeted(PurposeKind::Profiles, candidate),
                    );
                }
                io.commands.entity(search).insert(Expanded);
            }
            for (receipt, root, purpose, PathMetadata(metadata)) in &receipts.metadata {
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
                        io.commands
                            .entity(*candidate)
                            .insert((Profile, Metadata(metadata.clone())))
                            .remove::<Candidate>();
                    }
                    _ => {
                        io.commands.entity(*candidate).despawn();
                    }
                }
                io.commands.entity(receipt).despawn();
            }
            if !planned && !receipts.pending.iter().any(|(root, _)| root.0 == entity) {
                *phase = Phase::Caches;
            }
        }
    }
}

fn scan_caches(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    scan: Scan,
    directories: DirectoryScans,
    mut io: IoWriter,
) {
    for (entity, _request, captured, phase) in &mut requests {
        let Ok((_checkout, _, _, _)) = facts.get(captured.root) else {
            continue;
        };
        if *phase != Phase::Caches {
            continue;
        }
        let batch_size = directories.batch(entity);

        let mut _planned = false;
        for (profile, root, path) in &scan.profiles {
            if root.0 != entity {
                continue;
            }
            _planned = true;
            for name in [".fingerprint", "deps", "build", "incremental", "examples"] {
                let path = path.0.join(name);
                let candidate = io
                    .commands
                    .spawn((
                        Candidate,
                        Root(entity),
                        Cwd(path.clone()),
                        Name::new(name),
                        ChildOf(profile),
                    ))
                    .id();
                io.request(
                    Inspect(path),
                    entity,
                    Purpose::targeted(PurposeKind::Caches, candidate),
                );
            }
            if path.0.file_name() == Some(OsStr::new("release")) {
                io.request_batch(
                    path.0.clone(),
                    None,
                    batch_size,
                    entity,
                    Purpose::targeted(PurposeKind::CacheEntries, profile),
                );
            }
            io.commands.entity(profile).insert(Expanded);
        }
        for (receipt, root, purpose, PathMetadata(metadata)) in &receipts.metadata {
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
                    io.commands
                        .entity(*candidate)
                        .insert((Cache, Metadata(metadata.clone())))
                        .remove::<Candidate>();
                    if let Ok(path) = scan.paths.get(*candidate) {
                        if path.0.file_name() == Some(OsStr::new("incremental")) {
                            io.commands.entity(*candidate).insert(Incremental);
                            io.request_batch(
                                path.0.clone(),
                                None,
                                batch_size,
                                entity,
                                Purpose::targeted(PurposeKind::Increments, *candidate),
                            );
                        } else if path.0.file_name() == Some(OsStr::new("deps")) {
                            io.commands.entity(*candidate).insert(Deps);
                        }
                    }
                }
                _ => {
                    io.commands.entity(*candidate).despawn();
                }
            }
            io.commands.entity(receipt).despawn();
        }
    }
}

fn collect_caches(
    mut requests: Query<super::queries::RequestRow, super::queries::ActiveRequest>,
    facts: Query<super::queries::FactRow>,
    receipts: Receipts,
    directories: DirectoryScans,
    mut io: IoWriter,
) {
    for (entity, _request, captured, mut phase) in &mut requests {
        let Ok((checkout, settings, _, _)) = facts.get(captured.root) else {
            continue;
        };
        let host_name = settings
            .0
            .product(&checkout.root)
            .map(|product| product.value("VMUX_HOST_NAME").to_owned())
            .unwrap_or_else(|_| "Vmux".to_owned());
        let bundle_prefix = format!("{host_name} (");
        if *phase != Phase::Caches {
            continue;
        }
        let batch_size = directories.batch(entity);
        let mut continued = false;
        for (receipt, root, purpose, batch) in &receipts.entries {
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
                        io.commands.spawn((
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
                        io.commands.spawn((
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
                io.request_batch(
                    batch.path.clone(),
                    Some(next.clone()),
                    batch_size,
                    entity,
                    *purpose,
                );
            }
            io.commands.entity(receipt).despawn();
        }

        if !continued && !receipts.pending.iter().any(|(root, _)| root.0 == entity) {
            *phase = Phase::Usage;
        }
    }
}
