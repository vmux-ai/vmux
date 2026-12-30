use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, JobWake, Order, Ready};

use super::{
    Candidate, Complete, DecideStep, Development, Enumerated, Failed, Io, IoBundle, Observation,
    Owner, PendingReset, Phase, Purpose, PurposeKind, Received, Session, Store, Submitted, Suffix,
};
use crate::execution::Failure;
use crate::process_observation as obs;
use crate::reset::jobs::Rename;
use crate::storage_runtime::jobs::{
    CanonicalPath, Canonicalize, Capture, DirectoryEntries, Done, Inspect, PathMetadata,
    ReadDirectory, Remove, ToolOutput,
};
use crate::{CheckoutSettings, CheckoutSettingsItem};

pub(super) struct StepsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ApplyPhase {
    Prepare,
    Execute,
}

impl bevy_app::Plugin for StepsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ApplyPhase::Prepare, ApplyPhase::Execute)
                .chain()
                .in_set(DecideStep::Apply),
        )
        .add_systems(
            Update,
            (resolve, observe, timestamp)
                .chain()
                .in_set(ApplyPhase::Prepare),
        )
        .add_systems(
            Update,
            (stores, sessions, logs).chain().in_set(ApplyPhase::Execute),
        );
    }
}

fn resolve(
    mut requests: Query<(Entity, &PendingReset, &mut Phase), (Without<Failed>, Without<Complete>)>,
    paths: Query<&Cwd>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata)>,
    canonical: Query<(Entity, &Owner, &Purpose, &CanonicalPath)>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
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
                commands.spawn(IoBundle::from((
                    entity,
                    Purpose::new(PurposeKind::Root),
                    Canonicalize(path.0.clone()),
                )));
            } else {
                commands.entity(entity).insert(Complete);
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, canonical) in &canonical {
            if owner.0 != entity
                || !(purpose.kind == PurposeKind::Root && purpose.entity.is_none())
                || *phase != Phase::Canonical
            {
                continue;
            }
            commands.entity(entity).insert(Cwd(canonical.0.clone()));
            *phase = Phase::Observe;
            commands.entity(receipt).despawn();
        }
        if *phase == Phase::Select && !pending.iter().any(|owner| owner.0 == entity) {
            *phase = Phase::Inspect;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::new(PurposeKind::Root),
                Inspect(path.0.clone()),
            )));
        }
    }
}

fn observe(
    mut requests: Query<
        (
            Entity,
            &PendingReset,
            &mut Phase,
            Option<&Cwd>,
            Option<&Observation>,
        ),
        (Without<Failed>, Without<Complete>),
    >,
    obs_state: Query<(Has<Ready>, Has<obs::Drained>, Option<&obs::Failed>), With<obs::Spec>>,
    obs_uses: Query<
        (&obs::Owner, Option<&Name>, Option<&Cwd>),
        Or<(With<obs::Pid>, With<obs::Opened>)>,
    >,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, mut phase, path, observation) in &mut requests {
        if *phase != Phase::Observe {
            continue;
        }
        if let Some(observation) = observation {
            if let Ok((ready, drained, error)) = obs_state.get(observation.0) {
                if let Some(error) = error {
                    commands.entity(entity).insert(Failed(error.0.clone()));
                } else if ready && drained {
                    let Some(path) = path else {
                        continue;
                    };
                    let text = path.0.to_string_lossy();
                    let in_use = obs_uses.iter().any(|(owner, command, opened)| {
                        owner.0 == observation.0
                            && (command.is_some_and(|c| c.as_str().contains(text.as_ref()))
                                || opened.is_some_and(|o| o.0.starts_with(&path.0)))
                    });
                    if in_use {
                        commands.entity(entity).insert(Failed(Failure::message(
                            "Layout files are in use; quit that build before resetting",
                        )));
                    } else {
                        *phase = Phase::Timestamp;
                    }
                }
            }
            continue;
        }
        let observation = commands
            .spawn((
                obs::Spec {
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
    mut requests: Query<(Entity, &PendingReset, &mut Phase), (Without<Failed>, Without<Complete>)>,
    contexts: Query<CheckoutSettings>,
    results: Query<(Entity, &Owner, &Purpose, &ToolOutput)>,
    suffixes: Query<&Suffix>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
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
                commands
                    .entity(entity)
                    .insert(Failed(Failure::status(output.0.status)));
            } else {
                match str::from_utf8(&output.0.stdout) {
                    Ok(value) if !value.trim().is_empty() && !value.contains('/') => {
                        commands
                            .entity(entity)
                            .insert(Suffix(value.trim().to_owned()));
                        *phase = Phase::Stores;
                    }
                    _ => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid layout backup timestamp")));
                    }
                }
            }
            commands.entity(receipt).despawn();
        }
        if suffixes.contains(entity)
            || pending.iter().any(|owner| owner.0 == entity)
            || *phase != Phase::Timestamp
        {
            continue;
        }
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(request.context) else {
            continue;
        };
        commands.spawn(IoBundle::from((
            entity,
            Purpose::new(PurposeKind::Root),
            Capture {
                environment: settings.0.clone(),
                directory: checkout.root.clone(),
                program: "date".into(),
                arguments: vec!["+%Y%m%d-%H%M%S".into()],
            },
        )));
    }
}

fn stores(
    mut requests: Query<
        (
            Entity,
            &PendingReset,
            &mut Phase,
            &Cwd,
            Has<Enumerated>,
            Has<Development>,
            Option<&Suffix>,
        ),
        (Without<Failed>, Without<Complete>),
    >,
    files: Query<(Entity, &Owner, &Cwd), (With<Candidate>, Without<Submitted>)>,
    paths: Query<&Cwd>,
    metadata_receipts: Query<(Entity, &Owner, &Purpose, &PathMetadata)>,
    done_receipts: Query<(Entity, &Owner, &Purpose, &Done)>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, _, mut phase, path, enumerated, development, suffix) in &mut requests {
        if *phase != Phase::Stores {
            continue;
        }
        if !enumerated {
            commands.entity(entity).insert(Enumerated);
            for (order, name) in ["store.ron", "store.version"].into_iter().enumerate() {
                let file = commands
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
                commands.spawn(IoBundle::from((
                    entity,
                    Purpose::targeted(PurposeKind::Store, file),
                    Inspect(path.0.join(name)),
                )));
            }
            continue;
        }
        for (receipt, owner, purpose, metadata) in &metadata_receipts {
            if owner.0 != entity {
                continue;
            }
            if purpose.kind != PurposeKind::Store {
                continue;
            }
            let Some(file) = purpose.entity else { continue };
            let Ok(path) = paths.get(file) else {
                continue;
            };
            if metadata
                .0
                .as_ref()
                .is_some_and(|value| value.is_file() || value.is_symlink())
            {
                commands.entity(file).insert(Submitted);
                if development {
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::targeted(PurposeKind::Store, file),
                        Remove {
                            path: path.0.clone(),
                            directory: false,
                            lock: None,
                        },
                    )));
                } else if let Some(suffix) = suffix
                    && let Some(file_name) = path.0.file_name()
                {
                    let name = file_name.to_string_lossy();
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::targeted(PurposeKind::Store, file),
                        Rename {
                            source: path.0.clone(),
                            destination: path
                                .0
                                .with_file_name(format!("{name}.cleanup-{}", suffix.0)),
                        },
                    )));
                }
            } else {
                commands.entity(file).despawn();
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &done_receipts {
            if owner.0 == entity
                && purpose.kind == PurposeKind::Store
                && let Some(file) = purpose.entity
            {
                commands.entity(file).despawn();
                commands.entity(receipt).despawn();
            }
        }
        if !pending.iter().any(|owner| owner.0 == entity)
            && !files.iter().any(|(_, owner, _)| owner.0 == entity)
        {
            *phase = Phase::Sessions;
            commands.entity(entity).remove::<Enumerated>();
        }
    }
}

fn sessions(
    mut requests: Query<
        (Entity, &PendingReset, &mut Phase, &Cwd, Has<Enumerated>),
        (Without<Failed>, Without<Complete>),
    >,
    sessions_query: Query<(&Owner, &Cwd), With<Session>>,
    metadata_receipts: Query<(Entity, &Owner, &Purpose, &PathMetadata)>,
    entries_receipts: Query<(Entity, &Owner, &Purpose, &DirectoryEntries)>,
    done_receipts: Query<(Entity, &Owner, &Purpose, &Done)>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
) {
    for (entity, _, mut phase, path, enumerated) in &mut requests {
        if *phase != Phase::Sessions {
            continue;
        }
        if !enumerated {
            commands.entity(entity).insert(Enumerated);
            commands.spawn(IoBundle::from((
                entity,
                Purpose::new(PurposeKind::Profiles),
                Inspect(path.0.join("profiles")),
            )));
            continue;
        }
        let mut scheduled = false;
        for (receipt, owner, purpose, metadata) in &metadata_receipts {
            if owner.0 != entity {
                continue;
            }
            if purpose.kind == PurposeKind::Profiles
                && purpose.entity.is_none()
                && metadata.0.as_ref().is_some_and(|v| v.is_dir())
            {
                commands.spawn(IoBundle::from((
                    entity,
                    Purpose::new(PurposeKind::Profiles),
                    ReadDirectory(path.0.join("profiles")),
                )));
                scheduled = true;
            } else if purpose.kind == PurposeKind::Session
                && let Some(file) = purpose.entity
                && let Ok((_, path)) = sessions_query.get(file)
            {
                if metadata
                    .0
                    .as_ref()
                    .is_some_and(|v| v.is_file() || v.is_symlink())
                {
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::targeted(PurposeKind::Session, file),
                        Remove {
                            path: path.0.clone(),
                            directory: false,
                            lock: None,
                        },
                    )));
                    scheduled = true;
                } else {
                    commands.entity(file).despawn();
                }
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, entries) in &entries_receipts {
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
                let file = commands
                    .spawn((Session, Owner(entity), Cwd(path.clone()), ChildOf(entity)))
                    .id();
                commands.spawn(IoBundle::from((
                    entity,
                    Purpose::targeted(PurposeKind::Session, file),
                    Inspect(path),
                )));
                scheduled = true;
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &done_receipts {
            if owner.0 == entity
                && purpose.kind == PurposeKind::Session
                && let Some(file) = purpose.entity
            {
                commands.entity(file).despawn();
                commands.entity(receipt).despawn();
            }
        }
        if !scheduled
            && !pending.iter().any(|owner| owner.0 == entity)
            && !sessions_query.iter().any(|(owner, _)| owner.0 == entity)
        {
            *phase = Phase::Logs;
        }
    }
}

fn logs(
    mut requests: Query<(Entity, &PendingReset, &mut Phase), (Without<Failed>, Without<Complete>)>,
    paths: Query<&Cwd>,
    metadata: Query<(Entity, &Owner, &Purpose, &PathMetadata)>,
    done: Query<(Entity, &Owner, &Purpose, &Done)>,
    development: Query<(), With<Development>>,
    pending: Query<&Owner, (With<Io>, Without<Received>)>,
    mut commands: Commands,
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
                    commands.spawn(IoBundle::from((
                        entity,
                        Purpose::new(PurposeKind::Logs),
                        Remove {
                            path: path.0.join("logs"),
                            directory: value.is_dir(),
                            lock: None,
                        },
                    )));
                }
                _ => *phase = Phase::Done,
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &done {
            if owner.0 == entity && (purpose.kind == PurposeKind::Logs && purpose.entity.is_none())
            {
                received = true;
                *phase = Phase::Done;
                commands.entity(receipt).despawn();
            }
        }
        if !received && !pending.iter().any(|owner| owner.0 == entity) {
            commands.spawn(IoBundle::from((
                entity,
                Purpose::new(PurposeKind::Logs),
                Inspect(path.0.join("logs")),
            )));
        }
    }
}
