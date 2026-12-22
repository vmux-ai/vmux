use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, Order};

use super::{
    Candidate, Complete, DecideStep, Development, Enumerated, Failed, Layout, Observation, Owner,
    Pending, Phase, Purpose, PurposeKind, Receipts, Replies, Requests, Session, Store, Submitted,
    Suffix, Writer,
};
use crate::Settings;
use crate::execution::Failure;
use crate::process_observation;
use crate::repository::Checkout;
use crate::reset::jobs::Rename;
use crate::storage_runtime::jobs::{
    CanonicalPath, Canonicalize, Capture, Done, Inspect, PathMetadata, ReadDirectory, Remove,
    ToolOutput,
};

pub(super) struct StepsPlugin;

impl bevy_app::Plugin for StepsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (resolve, observe, timestamp, stores, sessions, logs)
                .chain()
                .in_set(DecideStep::Apply),
        );
    }
}

fn resolve(
    mut requests: Requests,
    paths: Query<&Cwd>,
    metadata: Replies<PathMetadata>,
    canonical: Replies<CanonicalPath>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, _, mut phase) in &mut requests {
        let Ok(path) = paths.get(entity) else {
            continue;
        };
        for (receipt, owner, purpose, metadata) in &metadata {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Root && purpose.entity.is_none())
                || *phase != Phase::Inspect
            {
                continue;
            }
            if metadata
                .0
                .as_ref()
                .is_some_and(|value| value.is_dir() || value.is_symlink())
            {
                *phase = Phase::Canonical;
                io.request(
                    entity,
                    Purpose::new(PurposeKind::Root),
                    Canonicalize(path.0.clone()),
                );
            } else {
                io.commands.entity(entity).insert(Complete);
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, canonical) in &canonical {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Root && purpose.entity.is_none())
                || *phase != Phase::Canonical
            {
                continue;
            }
            io.commands.entity(entity).insert(Cwd(canonical.0.clone()));
            *phase = Phase::Observe;
            io.commands.entity(receipt).despawn();
        }
        if *phase == Phase::Select && !pending.iter().any(|owner| owner.0 == entity) {
            *phase = Phase::Inspect;
            io.request(
                entity,
                Purpose::new(PurposeKind::Root),
                Inspect(path.0.clone()),
            );
        }
    }
}

fn observe(
    mut requests: Requests,
    paths: Query<&Cwd>,
    observations: Query<&Observation>,
    facts: process_observation::Facts,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, mut phase) in &mut requests {
        if *phase != Phase::Observe {
            continue;
        }
        if let Ok(observation) = observations.get(entity) {
            if let Some(error) = facts.error(observation.0) {
                commands.entity(entity).insert(Failed(error.clone()));
            } else if facts.ready(observation.0) {
                let Ok(path) = paths.get(entity) else {
                    continue;
                };
                if facts.uses(observation.0, &path.0) {
                    commands.entity(entity).insert(Failed(Failure::message(
                        "Layout files are in use; quit that build before resetting",
                    )));
                } else {
                    *phase = Phase::Timestamp;
                }
            }
            continue;
        }
        let observation = commands
            .spawn((
                process_observation::Request {
                    context: request.context,
                    attempt: request.attempt,
                },
                Owner(entity),
                ChildOf(entity),
            ))
            .id();
        commands.entity(entity).insert(Observation(observation));
        wake.0.wake_by_ref();
    }
}

fn timestamp(
    mut requests: Requests,
    contexts: Query<(&Checkout, &Settings)>,
    results: Replies<ToolOutput>,
    suffixes: Query<&Suffix>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, request, mut phase) in &mut requests {
        if *phase != Phase::Timestamp {
            continue;
        }
        for (receipt, owner, _, output) in &results {
            if owner.0 != entity {
                continue;
            }
            if !output.0.status.success() {
                io.fail(entity, Failure::status(output.0.status));
            } else {
                match std::str::from_utf8(&output.0.stdout) {
                    Ok(value) if !value.trim().is_empty() && !value.contains('/') => {
                        io.commands
                            .entity(entity)
                            .insert(Suffix(value.trim().to_owned()));
                        *phase = Phase::Stores;
                    }
                    _ => {
                        io.fail(entity, Failure::message("Invalid layout backup timestamp"));
                    }
                }
            }
            io.commands.entity(receipt).despawn();
        }
        if suffixes.contains(entity)
            || pending.iter().any(|owner| owner.0 == entity)
            || *phase != Phase::Timestamp
        {
            continue;
        }
        let Ok((checkout, settings)) = contexts.get(request.context) else {
            continue;
        };
        io.request(
            entity,
            Purpose::new(PurposeKind::Root),
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: "date".into(),
                arguments: vec!["+%Y%m%d-%H%M%S".into()],
            },
        );
    }
}

fn stores(mut requests: Requests, layout: Layout, receipts: Receipts, mut io: Writer) {
    for (entity, _, mut phase) in &mut requests {
        if *phase != Phase::Stores {
            continue;
        }
        let Ok(path) = layout.paths.get(entity) else {
            continue;
        };
        if !layout.enumerated.contains(entity) {
            io.commands.entity(entity).insert(Enumerated);
            for (order, name) in ["store.ron", "store.version"].into_iter().enumerate() {
                let file = io
                    .commands
                    .spawn((
                        Store,
                        Candidate,
                        Owner(entity),
                        Cwd(path.0.join(name)),
                        Name::new(name),
                        Order(order as u32),
                        ChildOf(entity),
                    ))
                    .id();
                io.request(
                    entity,
                    Purpose::targeted(PurposeKind::Store, file),
                    Inspect(path.0.join(name)),
                );
            }
            continue;
        }
        for (receipt, owner, purpose, metadata) in &receipts.metadata {
            if owner.0 != entity {
                continue;
            }
            let Some(file) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Store)
            else {
                continue;
            };
            let Ok(path) = layout.paths.get(*file) else {
                continue;
            };
            if metadata
                .0
                .as_ref()
                .is_some_and(|value| value.is_file() || value.is_symlink())
            {
                io.commands.entity(*file).insert(Submitted);
                if layout.development.contains(entity) {
                    io.request(
                        entity,
                        Purpose::targeted(PurposeKind::Store, *file),
                        Remove {
                            path: path.0.clone(),
                            directory: false,
                            lock: None,
                        },
                    );
                } else if let Ok(suffix) = layout.suffixes.get(entity) {
                    let name = path.0.file_name().unwrap().to_string_lossy();
                    io.request(
                        entity,
                        Purpose::targeted(PurposeKind::Store, *file),
                        Rename {
                            source: path.0.clone(),
                            destination: path
                                .0
                                .with_file_name(format!("{name}.cleanup-{}", suffix.0)),
                        },
                    );
                }
            } else {
                io.commands.entity(*file).despawn();
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &receipts.done {
            if owner.0 != entity {
                continue;
            }
            if let Some(file) = purpose
                .entity
                .as_ref()
                .filter(|_| purpose.kind == PurposeKind::Store)
            {
                io.commands.entity(*file).despawn();
                io.commands.entity(receipt).despawn();
            }
        }
        if !receipts.pending.iter().any(|owner| owner.0 == entity)
            && !layout.files.iter().any(|(_, owner, _)| owner.0 == entity)
        {
            *phase = Phase::Sessions;
            io.commands.entity(entity).remove::<Enumerated>();
        }
    }
}

fn sessions(mut requests: Requests, layout: Layout, receipts: Receipts, mut io: Writer) {
    for (entity, _, mut phase) in &mut requests {
        if *phase != Phase::Sessions {
            continue;
        }
        let Ok(path) = layout.paths.get(entity) else {
            continue;
        };
        if !layout.enumerated.contains(entity) {
            io.commands.entity(entity).insert(Enumerated);
            io.request(
                entity,
                Purpose::new(PurposeKind::Profiles),
                Inspect(path.0.join("profiles")),
            );
            continue;
        }
        let mut scheduled = false;
        for (receipt, owner, purpose, metadata) in &receipts.metadata {
            if owner.0 != entity {
                continue;
            }
            if purpose.kind == PurposeKind::Profiles
                && purpose.entity.is_none()
                && metadata.0.as_ref().is_some_and(|v| v.is_dir())
            {
                io.request(
                    entity,
                    Purpose::new(PurposeKind::Profiles),
                    ReadDirectory(path.0.join("profiles")),
                );
                scheduled = true;
            } else if purpose.kind == PurposeKind::Session
                && let Some(file) = purpose.entity
                && let Ok(path) = layout.paths.get(file)
            {
                if metadata
                    .0
                    .as_ref()
                    .is_some_and(|v| v.is_file() || v.is_symlink())
                {
                    io.request(
                        entity,
                        Purpose::targeted(PurposeKind::Session, file),
                        Remove {
                            path: path.0.clone(),
                            directory: false,
                            lock: None,
                        },
                    );
                    scheduled = true;
                } else {
                    io.commands.entity(file).despawn();
                }
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, entries) in &receipts.entries {
            if owner.0 != entity
                || purpose.kind != PurposeKind::Profiles
                || purpose.entity.is_some()
            {
                continue;
            }
            for (path, metadata) in &entries.0 {
                if !metadata.is_dir() {
                    continue;
                }
                let path = path.join("session.ron");
                let file = io
                    .commands
                    .spawn((Session, Owner(entity), Cwd(path.clone()), ChildOf(entity)))
                    .id();
                io.request(
                    entity,
                    Purpose::targeted(PurposeKind::Session, file),
                    Inspect(path),
                );
                scheduled = true;
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &receipts.done {
            if owner.0 == entity
                && purpose.kind == PurposeKind::Session
                && let Some(file) = purpose.entity
            {
                io.commands.entity(file).despawn();
                io.commands.entity(receipt).despawn();
            }
        }
        if !scheduled
            && !receipts.pending.iter().any(|owner| owner.0 == entity)
            && !layout.sessions.iter().any(|owner| owner.0 == entity)
        {
            *phase = Phase::Logs;
        }
    }
}

fn logs(
    mut requests: Requests,
    paths: Query<&Cwd>,
    metadata: Replies<PathMetadata>,
    done: Replies<Done>,
    development: Query<(), With<Development>>,
    pending: Pending,
    mut io: Writer,
) {
    for (entity, _, mut phase) in &mut requests {
        if *phase != Phase::Logs {
            continue;
        }
        if !development.contains(entity) {
            *phase = Phase::Done;
            continue;
        }
        let Ok(path) = paths.get(entity) else {
            continue;
        };
        let mut received = false;
        for (receipt, owner, purpose, metadata) in &metadata {
            if owner.0 != entity || !(purpose.kind == PurposeKind::Logs && purpose.entity.is_none())
            {
                continue;
            }
            received = true;
            match &metadata.0 {
                Some(value) if value.is_dir() || value.is_symlink() => {
                    io.request(
                        entity,
                        Purpose::new(PurposeKind::Logs),
                        Remove {
                            path: path.0.join("logs"),
                            directory: value.is_dir(),
                            lock: None,
                        },
                    );
                }
                _ => *phase = Phase::Done,
            }
            io.commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &done {
            if owner.0 == entity && (purpose.kind == PurposeKind::Logs && purpose.entity.is_none())
            {
                received = true;
                *phase = Phase::Done;
                io.commands.entity(receipt).despawn();
            }
        }
        if !received && !pending.iter().any(|owner| owner.0 == entity) {
            io.request(
                entity,
                Purpose::new(PurposeKind::Logs),
                Inspect(path.0.join("logs")),
            );
        }
    }
}
