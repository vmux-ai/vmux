use super::Complete;
use super::DecideStep;
use super::Failed;
use super::IoRequest;
use super::Owner;
use super::Root;
use super::Sequence;
use super::queries::Facts;
use super::requests::Capacity;
use super::requests::CapacityPhase;
use super::requests::ClearPhase;
use super::requests::SignPhase;
use super::requests::Signature;
use super::requests::SignaturePhase;
use super::state::CapacitySlot;
use super::state::EntriesSlot;
use super::state::Input;
use super::state::PathSlot;
use super::state::Sources;
use super::state::StagingPath;
use super::state::StampSlot;
use super::state::Target;
use crate::debug::jobs::CaptureOutput;
use crate::debug::jobs::CreateDirectory;
use crate::debug::jobs::DirectoryEntries;
use crate::debug::jobs::InspectPath;
use crate::debug::jobs::PathMetadata;
use crate::debug::jobs::ReadDirectory;
use crate::debug::jobs::RemoveFile;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::Order;

pub(super) struct MaintenancePlugin;

impl bevy_app::Plugin for MaintenancePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (capacity, clear_start, clear_finish, sign)
                .chain()
                .in_set(DecideStep::Maintenance),
        );
    }
}

fn capacity(
    mut requests: Query<
        super::queries::RequestRow<Capacity, CapacityPhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    targets: Query<&Target>,
    mut commands: Commands,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let Capacity { minimum } = request;
        if facts.pending(entity) {
            continue;
        }
        match *phase {
            CapacityPhase::Start => {
                commands
                    .entity(entity)
                    .insert(Target(checkout.target.clone()));
                *phase = CapacityPhase::Inspect;
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    InspectPath(checkout.target.clone()),
                    PathSlot,
                )));
            }
            CapacityPhase::Inspect => {
                let Some(PathMetadata(metadata)) = facts.get::<_, PathSlot>(entity) else {
                    continue;
                };
                let Ok(target) = targets.get(entity) else {
                    continue;
                };
                if metadata.is_some() {
                    *phase = CapacityPhase::Read;
                    commands.spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        None,
                        CaptureOutput::new(
                            &settings.0,
                            &checkout.root,
                            "df".into(),
                            vec!["-Pk".into(), target.0.clone().into_os_string()],
                        ),
                        CapacitySlot,
                    )));
                } else if let Some(parent) = target.0.parent() {
                    let parent = parent.to_owned();
                    commands.entity(entity).insert(Target(parent.clone()));
                    commands.spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        None,
                        InspectPath(parent),
                        PathSlot,
                    )));
                } else {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message("Cannot find target filesystem")));
                }
            }
            CapacityPhase::Read => {
                let Some(text) = facts.text::<CapacitySlot>(entity) else {
                    continue;
                };
                let free = match text.lines().nth(1) {
                    Some(line) => match line.split_whitespace().nth(3) {
                        Some(value) => match value.parse::<u64>() {
                            Ok(value) => value.checked_mul(1024),
                            Err(_) => None,
                        },
                        None => None,
                    },
                    None => None,
                };
                match free {
                    Some(free) if free >= *minimum => {
                        commands.entity(entity).insert(Complete);
                    }
                    Some(_) => {
                        commands.entity(entity).insert(Failed(Failure::message(format!(
                            "Insufficient build space: need {} GiB free; stop unused apps/builds and run vmux cache clean --apply",
                            *minimum as f64 / crate::policy::GIB as f64,
                        ))));
                    }
                    None => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message("Invalid filesystem capacity")));
                    }
                }
            }
        }
    }
}

fn clear_start(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Clear, ClearPhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != ClearPhase::Start || facts.pending(entity) {
            continue;
        }
        let Ok(config) =
            crate::project_config::DxProjectConfig::load(&checkout.root).map_err(|error| {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
            })
        else {
            continue;
        };
        let alias = if config.targets.uses_macos_app_bundle() {
            match settings.0.product(&checkout.root) {
                Ok(product) => Some(
                    crate::repository::CheckoutDirectory::from((checkout, "release"))
                        .0
                        .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME"))),
                ),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    continue;
                }
            }
        } else {
            None
        };
        let debug = crate::repository::CheckoutDirectory::from((checkout, "debug")).0;
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    CreateDirectory(debug.clone()),
                    (),
                )))
                .id(),
        );
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    InspectPath(debug.join(".vmux-dev-ready")),
                    StampSlot,
                )))
                .id(),
        );
        let previous = Some(
            commands
                .spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    previous,
                    ReadDirectory(debug),
                    EntriesSlot,
                )))
                .id(),
        );
        if let Some(alias) = alias {
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                InspectPath(alias),
                PathSlot,
            )));
        }
        *phase = ClearPhase::Inspect;
    }
}

fn clear_finish(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Clear, ClearPhase>,
        super::queries::ActiveRequest,
    >,
    facts: Facts,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase == ClearPhase::Start || facts.pending(entity) {
            continue;
        }
        if *phase == ClearPhase::Finish {
            commands.entity(entity).insert(Complete);
            continue;
        }
        let mut previous = None;
        let Ok(config) =
            crate::project_config::DxProjectConfig::load(&checkout.root).map_err(|error| {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
            })
        else {
            continue;
        };
        let alias = if config.targets.uses_macos_app_bundle() {
            match settings.0.product(&checkout.root) {
                Ok(product) => Some(
                    crate::repository::CheckoutDirectory::from((checkout, "release"))
                        .0
                        .join(format!("{} Dev.app", product.value("VMUX_HOST_NAME"))),
                ),
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    continue;
                }
            }
        } else {
            None
        };
        if let Some(PathMetadata(Some(_))) = facts.get::<_, StampSlot>(entity) {
            previous = Some(
                commands
                    .spawn(IoRequest::from((
                        &mut *sequence,
                        entity,
                        previous,
                        RemoveFile(
                            crate::repository::CheckoutDirectory::from((checkout, "debug"))
                                .0
                                .join(".vmux-dev-ready"),
                        ),
                        (),
                    )))
                    .id(),
            );
        }
        if let Some(DirectoryEntries(entries)) = facts.get::<_, EntriesSlot>(entity) {
            for (path, metadata) in entries {
                if metadata.is_file()
                    && !metadata.file_type().is_symlink()
                    && StagingPath(path).is_stale_tmp()
                {
                    previous = Some(
                        commands
                            .spawn(IoRequest::from((
                                &mut *sequence,
                                entity,
                                previous,
                                RemoveFile(path.clone()),
                                (),
                            )))
                            .id(),
                    );
                }
            }
        }
        if let Some(alias) = alias
            && let Some(PathMetadata(Some(metadata))) = facts.get::<_, PathSlot>(entity)
            && metadata.file_type().is_symlink()
        {
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                previous,
                RemoveFile(alias),
                (),
            )));
        }
        *phase = ClearPhase::Finish;
    }
}

fn sign(
    mut requests: Query<
        super::queries::RequestRow<super::requests::Sign, SignPhase>,
        super::queries::ActiveRequest,
    >,
    roots: Query<&Root>,
    children: Query<(&ChildOf, Option<&Complete>, Option<&Failed>), With<Sources>>,
    mut commands: Commands,
) {
    for (entity, _, checkout, settings, mut phase, _) in &mut requests {
        if *phase == SignPhase::Start {
            let items =
                match super::requests::DevSignatureTargets::try_from((checkout, &settings.0)) {
                    Ok(super::requests::DevSignatureTargets(items)) => items,
                    Err(error) => {
                        commands
                            .entity(entity)
                            .insert(Failed(Failure::message(error.to_string())));
                        continue;
                    }
                };
            let Ok(root) = roots.get(entity) else {
                continue;
            };
            for (path, identifier, entitlements) in items {
                let signature = commands
                    .spawn((
                        Signature {
                            path: path.clone(),
                            binary: path.clone(),
                            stamp: path.with_extension("dev-signed"),
                            identifier: Some(identifier.clone()),
                            suffix: format!("\n{identifier}"),
                        },
                        checkout.clone(),
                        settings.clone(),
                        Root(root.0),
                        SignaturePhase::Start,
                        Sequence(0),
                        Sources,
                        Owner(entity),
                        ChildOf(entity),
                    ))
                    .id();
                if let Some(entitlements) = entitlements {
                    commands.spawn((Input(entitlements), Order(1), ChildOf(signature)));
                }
                commands.spawn((Input(path), Order(0), ChildOf(signature)));
            }
            *phase = SignPhase::Waiting;
        } else {
            let mut pending = false;
            for (parent, complete, failed) in &children {
                if parent.parent() != entity {
                    continue;
                }
                if let Some(failed) = failed {
                    commands.entity(entity).insert(failed.clone());
                    pending = true;
                    break;
                }
                pending |= complete.is_none();
            }
            if !pending {
                commands.entity(entity).insert(Complete);
            }
        }
    }
}
