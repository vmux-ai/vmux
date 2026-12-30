use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{AsyncIoTask, TaskError};

use super::io::{Brewfile, BrewfileMerge, BrewfileWritten, ManifestBytes, Paths};
use super::migration::{MigrationOutcome, PendingMigration};
use super::{
    AcquiredLease, Failure, Idle, Reading, RetainedHere, Store, StoreLease, ToolsManifest,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ReadPhase {
    Acquire,
    Load,
    Brewfile,
}

pub(super) struct ReadPlugin;

impl Plugin for ReadPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ReadPhase::Acquire, ReadPhase::Load, ReadPhase::Brewfile)
                .chain()
                .in_set(ReadSet),
        )
        .add_systems(
            Update,
            (cancel, begin, lease, migrate)
                .chain()
                .in_set(ReadPhase::Acquire),
        )
        .add_systems(Update, (read, decode).chain().in_set(ReadPhase::Load))
        .add_systems(
            Update,
            (brewfile, reconcile, write, finish)
                .chain()
                .in_set(ReadPhase::Brewfile),
        );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct ReadSet;

#[derive(Component)]
pub struct ReadSpec {
    pub retain_lease: bool,
}

#[derive(Component)]
pub struct ReadOutcome(pub Result<ToolsManifest, String>);

#[derive(Component)]
struct Active;
#[derive(Component)]
struct Acquire;
#[derive(Component)]
struct Migrate;
#[derive(Component)]
struct Read;
#[derive(Component)]
struct ReadBrewfile;
#[derive(Component)]
struct WriteBrewfile;
#[derive(Component)]
struct Done;
#[derive(Component)]
struct Manifest(ToolsManifest);

fn cancel(
    requests: Query<
        (Entity, &vmux_ecs::OperationState, Has<Active>),
        (With<ReadSpec>, Idle, Without<PendingMigration>),
    >,
    mut commands: Commands,
) {
    for (entity, state, active) in &requests {
        if matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        let mut request = commands.entity(entity);
        if active {
            request
                .remove::<(Acquire, Migrate, Read, ReadBrewfile, WriteBrewfile)>()
                .insert((Failure("tool storage read canceled".into()), Done));
        } else {
            request
                .remove::<ReadSpec>()
                .insert(ReadOutcome(Err("tool storage read canceled".into())));
        }
    }
}

fn begin(
    requests: Query<
        (Entity, &Store, Has<vmux_ecs::OperationRetained>),
        (With<ReadSpec>, Without<Active>, Without<super::WriteSpec>),
    >,
    mut commands: Commands,
) {
    for (entity, store, retained) in &requests {
        if !retained {
            commands
                .entity(entity)
                .insert((vmux_ecs::OperationRetained, RetainedHere));
        }
        commands
            .entity(entity)
            .remove::<(ReadOutcome, Failure)>()
            .insert((Active, Reading, Acquire, Paths::from(store)));
    }
}

fn lease(
    requests: Query<
        (
            Entity,
            Option<&Store>,
            Option<&StoreLease>,
            Option<&TaskError<StoreLease>>,
        ),
        (With<Active>, With<Acquire>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, store, guard, failure) in &requests {
        let Some(store) = store else {
            commands
                .entity(entity)
                .remove::<Acquire>()
                .insert((Failure("tool store is unavailable".into()), Done));
            continue;
        };
        if let Some(error) = failure {
            commands
                .entity(entity)
                .remove::<Acquire>()
                .insert((Failure(error.to_string()), Done));
        } else if guard.is_some() {
            commands
                .entity(entity)
                .remove::<Acquire>()
                .insert((Migrate, PendingMigration { for_write: false }));
        } else {
            let store = store.clone();
            commands.entity(entity).insert((
                AcquiredLease,
                AsyncIoTask::spawn(async move {
                    Ok::<_, String>(StoreLease {
                        _lease: store.execution.lease_async().await,
                    })
                }),
            ));
        }
    }
}

fn migrate(
    requests: Query<(Entity, &MigrationOutcome), (With<Active>, With<Migrate>, Idle)>,
    mut commands: Commands,
) {
    for (entity, result) in &requests {
        commands
            .entity(entity)
            .remove::<(Migrate, MigrationOutcome)>();
        match &result.0 {
            Ok(()) => {
                commands.entity(entity).insert(Read);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((Failure(error.clone()), Done));
            }
        }
    }
}

fn read(
    requests: Query<
        (Entity, &Paths),
        (
            With<Active>,
            With<Read>,
            Idle,
            Without<ManifestBytes>,
            Without<TaskError<ManifestBytes>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, paths) in &requests {
        let paths = paths.clone();
        commands
            .entity(entity)
            .insert(AsyncIoTask::spawn(async move {
                ManifestBytes::try_from(&paths)
            }));
    }
}

fn decode(
    requests: Query<
        (
            Entity,
            Option<&ManifestBytes>,
            Option<&TaskError<ManifestBytes>>,
        ),
        (With<Active>, With<Read>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, bytes, failure) in &requests {
        let result = match (bytes, failure) {
            (_, Some(failure)) => Err(failure.to_string()),
            (Some(bytes), _) => match &bytes.0 {
                Some(bytes) => {
                    ToolsManifest::try_from(bytes.as_str()).map_err(|error| error.to_string())
                }
                None => Ok(ToolsManifest::default()),
            },
            _ => continue,
        };
        commands
            .entity(entity)
            .remove::<(Read, ManifestBytes, TaskError<ManifestBytes>)>();
        match result {
            Ok(manifest) => {
                if manifest.version != ToolsManifest::default().version {
                    commands.entity(entity).insert((
                        Failure(format!(
                            "unsupported tools manifest version: {}",
                            manifest.version
                        )),
                        Done,
                    ));
                    continue;
                }
                let mut manifest = manifest;
                let () = (&mut manifest).into();
                commands
                    .entity(entity)
                    .insert((Manifest(manifest), ReadBrewfile));
            }
            Err(error) => {
                commands.entity(entity).insert((Failure(error), Done));
            }
        }
    }
}

fn brewfile(
    requests: Query<(Entity, &Paths), (With<Active>, With<ReadBrewfile>, Idle, Without<Brewfile>)>,
    mut commands: Commands,
) {
    for (entity, paths) in &requests {
        let paths = paths.clone();
        commands.entity(entity).insert(AsyncIoTask::spawn(
            async move { Brewfile::try_from(&paths) },
        ));
    }
}

fn reconcile(
    mut requests: Query<
        (Entity, &Brewfile, &mut Manifest),
        (With<Active>, With<ReadBrewfile>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, brewfile, mut manifest) in &mut requests {
        commands.entity(entity).remove::<ReadBrewfile>();
        if brewfile.is_file {
            let source = match &brewfile.source {
                Ok(source) => source,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((Failure(error.clone()), Done));
                    continue;
                }
            };
            let imported = crate::BrewfileImport::from(source.as_str());
            for (provider, packages) in [
                ("homebrew-formula", imported.formulae),
                ("homebrew-cask", imported.casks),
            ] {
                if packages.is_empty() {
                    manifest.0.packages.remove(provider);
                } else {
                    manifest.0.packages.insert(provider.to_string(), packages);
                }
            }
            let () = (&mut manifest.0).into();
            commands.entity(entity).insert(Done);
        } else {
            commands.entity(entity).insert(WriteBrewfile);
        }
    }
}

fn write(
    requests: Query<
        (
            Entity,
            &Paths,
            &Manifest,
            &Brewfile,
            Option<&BrewfileWritten>,
            Option<&TaskError<BrewfileWritten>>,
        ),
        (With<Active>, With<WriteBrewfile>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, paths, manifest, brewfile, written, failure) in &requests {
        if let Some(failure) = failure {
            commands
                .entity(entity)
                .insert((Failure(failure.to_string()), Done))
                .remove::<WriteBrewfile>();
            continue;
        }
        let formulae = manifest
            .0
            .packages
            .get("homebrew-formula")
            .into_iter()
            .flatten()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let casks = manifest
            .0
            .packages
            .get("homebrew-cask")
            .into_iter()
            .flatten()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        if written.is_some() || formulae.is_empty() && casks.is_empty() && !brewfile.exists {
            commands
                .entity(entity)
                .insert(Done)
                .remove::<WriteBrewfile>();
        } else {
            let source = String::from(BrewfileMerge {
                source: brewfile.source.as_deref().unwrap_or_default(),
                formulae: &formulae,
                casks: &casks,
            });
            let paths = paths.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    BrewfileWritten::try_from((&paths, source))
                }));
        }
    }
}

fn finish(
    requests: Query<
        (
            Entity,
            &ReadSpec,
            Option<&Manifest>,
            Option<&Failure>,
            Has<AcquiredLease>,
        ),
        (With<Active>, With<Done>, Idle),
    >,
    mut commands: Commands,
    retained: Query<(), With<RetainedHere>>,
) {
    for (entity, request, manifest, failure, acquired) in &requests {
        let result = match (failure, manifest) {
            (Some(failure), _) => Err(failure.0.clone()),
            (None, Some(manifest)) => Ok(manifest.0.clone()),
            (None, None) => Err("tools manifest was not loaded".into()),
        };
        if acquired && !request.retain_lease {
            commands.entity(entity).remove::<StoreLease>();
        }
        if retained.contains(entity) {
            commands
                .entity(entity)
                .remove::<(RetainedHere, vmux_ecs::OperationRetained)>();
        }
        commands
            .entity(entity)
            .insert(ReadOutcome(result))
            .remove::<(
                Active,
                Reading,
                ReadSpec,
                Done,
                Manifest,
                Paths,
                Brewfile,
                AcquiredLease,
                MigrationOutcome,
                Failure,
            )>();
        commands.entity(entity).remove::<(
            BrewfileWritten,
            TaskError<BrewfileWritten>,
            TaskError<StoreLease>,
        )>();
    }
}
