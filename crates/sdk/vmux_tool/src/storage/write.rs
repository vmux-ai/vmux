use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use vmux_ecs::{IoTask, TaskError};

use super::io::{Brewfile, BrewfileMerge, BrewfileWritten, ManifestWritten, Paths, StorageIo};
use super::migration::{MigrationOutcome, PendingMigration};
use super::{
    AcquiredLease, Failure, Idle, RetainedHere, Store, StoreLease, ToolsManifest, Writing,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum WritePhase {
    Acquire,
    Commit,
}

pub(super) struct WritePlugin;

impl Plugin for WritePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (WritePhase::Acquire, WritePhase::Commit)
                .chain()
                .in_set(WriteSet),
        )
        .add_systems(
            Update,
            (cancel, begin, lease, migrate)
                .chain()
                .in_set(WritePhase::Acquire),
        )
        .add_systems(
            Update,
            (manifest, brewfile, write, finish)
                .chain()
                .in_set(WritePhase::Commit),
        );
    }
}

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct WriteSet;

#[derive(Component)]
pub struct WriteSpec {
    pub manifest: ToolsManifest,
    pub retain_lease: bool,
}

#[derive(Component)]
pub struct ManifestOnly;

#[derive(Component, Clone, Default)]
pub struct ManifestReceipt(Arc<AtomicBool>);

pub struct ManifestReceiptOps<'a>(pub &'a ManifestReceipt);

impl ManifestReceiptOps<'_> {
    pub fn published(&self) -> bool {
        self.0.0.load(Ordering::Acquire)
    }

    pub fn record(&self) {
        self.0.0.store(true, Ordering::Release);
    }
}

#[derive(Component)]
pub struct WriteOutcome(pub Result<(), String>);

#[derive(Component)]
pub struct BrewfileTemplate(pub String);

#[derive(Component)]
struct Active;
#[derive(Component)]
struct Acquire;
#[derive(Component)]
struct Migrate;
#[derive(Component)]
struct WriteManifest;
#[derive(Component)]
struct ReadBrewfile;
#[derive(Component)]
struct WriteBrewfile;
#[derive(Component)]
struct Done;

fn cancel(
    requests: Query<
        (Entity, &vmux_ecs::OperationState, Has<Active>),
        (With<WriteSpec>, Idle, Without<PendingMigration>),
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
                .remove::<(Acquire, Migrate, WriteManifest, ReadBrewfile, WriteBrewfile)>()
                .insert((Failure("tool storage write canceled".into()), Done));
        } else {
            request
                .remove::<WriteSpec>()
                .insert(WriteOutcome(Err("tool storage write canceled".into())));
        }
    }
}

fn begin(
    requests: Query<
        (Entity, &Store, Has<vmux_ecs::OperationRetained>),
        (With<WriteSpec>, Without<Active>, Without<super::ReadSpec>),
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
            .remove::<(WriteOutcome, Failure)>()
            .insert((
                Active,
                Writing,
                Acquire,
                Paths::from_store(store),
                ManifestReceipt::default(),
            ));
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
                .insert((Migrate, PendingMigration { for_write: true }));
        } else {
            let store = store.clone();
            commands.entity(entity).insert((
                AcquiredLease,
                IoTask::spawn(async move {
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
                commands.entity(entity).insert(WriteManifest);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((Failure(error.clone()), Done));
            }
        }
    }
}

fn manifest(
    requests: Query<
        (
            Entity,
            &Paths,
            &WriteSpec,
            &ManifestReceipt,
            Has<ManifestOnly>,
            Option<&ManifestWritten>,
            Option<&TaskError<ManifestWritten>>,
        ),
        (With<Active>, With<WriteManifest>, Idle),
    >,
    mut commands: Commands,
) {
    for (entity, paths, request, receipt, manifest_only, written, failure) in &requests {
        if let Some(failure) = failure {
            commands
                .entity(entity)
                .remove::<WriteManifest>()
                .insert((Failure(failure.to_string()), Done));
        } else if written.is_some() {
            let mut entity = commands.entity(entity);
            entity.remove::<WriteManifest>();
            if manifest_only {
                entity.insert(Done);
            } else {
                entity.insert(ReadBrewfile);
            }
        } else {
            let source = match String::try_from(&request.manifest) {
                Ok(source) => source,
                Err(error) => {
                    commands
                        .entity(entity)
                        .remove::<WriteManifest>()
                        .insert((Failure(error.to_string()), Done));
                    continue;
                }
            };
            let paths = paths.clone();
            let receipt = receipt.clone();
            commands.entity(entity).insert(IoTask::spawn(async move {
                StorageIo::from(&paths).write_manifest(source, receipt)
            }));
        }
    }
}

fn brewfile(
    requests: Query<(Entity, &Paths), (With<Active>, With<ReadBrewfile>, Idle, Without<Brewfile>)>,
    mut commands: Commands,
) {
    for (entity, paths) in &requests {
        let paths = paths.clone();
        commands.entity(entity).insert(IoTask::spawn(async move {
            StorageIo::from(&paths).read_brewfile()
        }));
    }
}

fn write(
    requests: Query<
        (
            Entity,
            &Paths,
            &WriteSpec,
            &Brewfile,
            Option<&BrewfileWritten>,
            Option<&TaskError<BrewfileWritten>>,
            Option<&BrewfileTemplate>,
        ),
        (
            With<Active>,
            Idle,
            Or<(With<ReadBrewfile>, With<WriteBrewfile>)>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, paths, request, brewfile, written, failure, template) in &requests {
        commands.entity(entity).remove::<ReadBrewfile>();
        if let Some(failure) = failure {
            commands
                .entity(entity)
                .remove::<WriteBrewfile>()
                .insert((Failure(failure.to_string()), Done));
            continue;
        }
        let formulae = request
            .manifest
            .packages
            .get("homebrew-formula")
            .into_iter()
            .flatten()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let casks = request
            .manifest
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
                .remove::<WriteBrewfile>()
                .insert(Done);
        } else if template.is_none()
            && brewfile.exists
            && let Err(error) = &brewfile.source
        {
            commands
                .entity(entity)
                .remove::<WriteBrewfile>()
                .insert((Failure(error.clone()), Done));
        } else {
            let source = String::from(BrewfileMerge {
                source: if let Some(template) = template {
                    template.0.as_str()
                } else {
                    brewfile.source.as_deref().unwrap_or_default()
                },
                formulae: &formulae,
                casks: &casks,
            });
            let paths = paths.clone();
            commands.entity(entity).insert((
                WriteBrewfile,
                IoTask::spawn(async move { StorageIo::from(&paths).write_brewfile(source) }),
            ));
        }
    }
}

fn finish(
    requests: Query<
        (Entity, &WriteSpec, Option<&Failure>, Has<AcquiredLease>),
        (With<Active>, With<Done>, Idle),
    >,
    mut commands: Commands,
    retained: Query<(), With<RetainedHere>>,
) {
    for (entity, request, failure, acquired) in &requests {
        let result = failure
            .map(|failure| Err(failure.0.clone()))
            .unwrap_or(Ok(()));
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
            .insert(WriteOutcome(result))
            .remove::<(
                Active,
                Writing,
                WriteSpec,
                Done,
                Paths,
                Brewfile,
                AcquiredLease,
                Failure,
                ManifestOnly,
                BrewfileTemplate,
                MigrationOutcome,
            )>();
        commands.entity(entity).remove::<(
            BrewfileWritten,
            ManifestWritten,
            TaskError<BrewfileWritten>,
            TaskError<ManifestWritten>,
            TaskError<StoreLease>,
        )>();
    }
}
