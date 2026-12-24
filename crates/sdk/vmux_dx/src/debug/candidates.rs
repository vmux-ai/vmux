use super::DecideStep;
use super::Failed;
use super::IoWriter;
use super::queries::Facts;
use super::requests::Run;
use super::requests::RunPhase;
use super::state::EntriesSlot;
use super::state::PathSlot;
use crate::debug::jobs::DirectoryEntries;
use crate::debug::jobs::PathMetadata;
use crate::execution::Failure;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::JobWake;

pub(super) struct CandidatesPlugin;

impl bevy_app::Plugin for CandidatesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (inspect_package, collect_local_entries)
                .chain()
                .in_set(DecideStep::Candidates),
        );
    }
}

fn inspect_package(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Inspect) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || !(profile != "local" && profile != "dev") {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        let config = match crate::project_config::DxProjectConfig::load(&checkout.root) {
            Ok(config) => config,
            Err(error) => {
                io.commands
                    .entity(entity)
                    .insert(Failed(Failure::message(error.to_string())));
                continue;
            }
        };
        if !config.targets.uses_macos_app_bundle() {
            match facts.get::<_, PathSlot>(entity) {
                Some(PathMetadata(None)) => *phase = RunPhase::Missing,
                Some(PathMetadata(Some(metadata))) if metadata.is_file() => {
                    *phase = RunPhase::Execute;
                }
                Some(PathMetadata(Some(_))) => {
                    io.commands.entity(entity).insert(Failed(Failure::message(
                        "Release binary target is not a regular file",
                    )));
                    continue;
                }
                None => continue,
            }
            if *phase != previous_phase {
                wake.0.wake_by_ref();
            }
            continue;
        }
        if let Err(error) = settings.0.product(&checkout.root) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        match facts.get::<_, PathSlot>(entity) {
            Some(PathMetadata(None)) => {
                *phase = RunPhase::Missing;
                wake.0.wake_by_ref();
                continue;
            }
            Some(PathMetadata(Some(metadata))) if metadata.is_dir() => {}
            Some(PathMetadata(Some(_))) => {
                io.commands.entity(entity).insert(Failed(Failure::message(
                    "App bundle target is not a directory",
                )));
                continue;
            }
            None => continue,
        }
        *phase = RunPhase::Verify;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}

fn collect_local_entries(
    mut requests: Query<super::queries::RequestRow<Run, RunPhase>, super::queries::ActiveRequest>,
    facts: Facts,
    wake: Res<JobWake>,
    mut io: IoWriter,
) {
    for (entity, request, checkout, settings, mut phase, _sequence) in &mut requests {
        if !matches!(*phase, RunPhase::Inputs) {
            continue;
        }

        let Run {
            profile, platform, ..
        } = request;
        if platform != "desktop" || profile != "local" {
            continue;
        }
        if facts.pending(entity) {
            continue;
        }
        let previous_phase = *phase;
        if let Err(error) = settings.0.product(&checkout.root) {
            io.commands
                .entity(entity)
                .insert(Failed(Failure::message(error.to_string())));
            continue;
        }

        let Some(DirectoryEntries(snapshot)) = facts.get::<_, EntriesSlot>(entity) else {
            continue;
        };
        let mut failed = false;
        for (path, metadata) in snapshot {
            let modified = match metadata.modified() {
                Ok(modified) => modified,
                Err(error) => {
                    io.commands
                        .entity(entity)
                        .insert(Failed(Failure::message(error.to_string())));
                    failed = true;
                    break;
                }
            };
            io.commands.spawn((
                crate::local::Entry {
                    path: path.clone(),
                    modified,
                    directory: metadata.is_dir(),
                    symlink: metadata.file_type().is_symlink(),
                },
                ChildOf(entity),
            ));
        }
        if failed {
            continue;
        }
        *phase = RunPhase::Select;

        if *phase != previous_phase {
            wake.0.wake_by_ref();
        }
    }
}
