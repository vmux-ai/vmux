use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryFilter;
use vmux_ecs::{AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, JobWake, TaskError};
use vmux_path::BoundedFile;

use crate::{Store, ToolsManifest};
pub use io::Migrated;
pub use legacy::{LegacyMigrationError, LegacyToolsMigration};
pub(crate) use local_fs::IoFs;
pub use local_fs::MAX_CONFIG_READ_BYTES;
pub use read::{ReadOutcome, ReadSpec};
pub use write::{BrewfileTemplate, ManifestOnly, ManifestReceipt, WriteOutcome, WriteSpec};

mod io;
mod legacy;
mod local_fs;
mod migration;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub struct StoragePlugin;

impl Plugin for StoragePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            AsyncIoTaskPlugin::<StoreLease>::default(),
            AsyncIoTaskPlugin::<Migrated>::default(),
            AsyncIoTaskPlugin::<io::ManifestBytes>::default(),
            AsyncIoTaskPlugin::<io::Brewfile>::default(),
            AsyncIoTaskPlugin::<io::ManifestWritten>::default(),
            AsyncIoTaskPlugin::<io::BrewfileWritten>::default(),
            AsyncIoTaskPlugin::<FileBytes>::default(),
            migration::MigrationPlugin,
            read::ReadPlugin,
            write::WritePlugin,
        ))
        .configure_sets(Update, AsyncIoTaskSet::all().before(admit))
        .configure_sets(
            Update,
            (read::ReadSet, write::WriteSet).after(crate::ToolTaskSet::Start),
        )
        .add_systems(
            Update,
            (
                admit.before(read::ReadSet).before(write::WriteSet),
                read_file,
            ),
        )
        .add_systems(PostUpdate, wake);
    }
}

#[derive(Component)]
pub struct PendingFileRead(pub PathBuf);

#[derive(Component)]
pub struct FileReadOutcome(pub Result<String, String>);

#[derive(Component)]
struct FileBytes(String);

#[derive(Component, Clone)]
pub struct StoreLease {
    pub _lease: crate::manifest::Lease,
}

#[derive(Component)]
struct AcquiredLease;

#[derive(Component)]
struct Reading;

#[derive(Component)]
struct Writing;

#[derive(Component)]
struct RetainedHere;

#[derive(QueryFilter)]
struct Idle {
    _store_lease: Without<AsyncIoTask<StoreLease>>,
    _migrated: Without<AsyncIoTask<Migrated>>,
    _manifest_bytes: Without<AsyncIoTask<io::ManifestBytes>>,
    _brewfile: Without<AsyncIoTask<io::Brewfile>>,
    _manifest_written: Without<AsyncIoTask<io::ManifestWritten>>,
    _brewfile_written: Without<AsyncIoTask<io::BrewfileWritten>>,
    _file_bytes: Without<AsyncIoTask<FileBytes>>,
}

#[derive(Component)]
struct Failure(String);

fn admit(
    requests: Query<(
        Entity,
        Option<&ReadSpec>,
        Option<&WriteSpec>,
        Has<Reading>,
        Has<Writing>,
        Has<Store>,
    )>,
    mut commands: Commands,
) {
    for (entity, read, write, reading, writing, source) in &requests {
        if read.is_none() && write.is_none() {
            continue;
        }
        if !source && !reading && !writing {
            if read.is_some() {
                commands
                    .entity(entity)
                    .remove::<ReadSpec>()
                    .insert(ReadOutcome(Err("tool store is unavailable".into())));
            }
            if write.is_some() {
                commands
                    .entity(entity)
                    .remove::<WriteSpec>()
                    .insert(WriteOutcome(Err("tool store is unavailable".into())));
            }
        } else if read.is_some() && write.is_some() {
            if !reading {
                commands
                    .entity(entity)
                    .remove::<ReadSpec>()
                    .insert(ReadOutcome(Err(
                        "another storage request is already pending".into(),
                    )));
            }
            if !writing {
                commands
                    .entity(entity)
                    .remove::<WriteSpec>()
                    .insert(WriteOutcome(Err(
                        "another storage request is already pending".into(),
                    )));
            }
        }
    }
}

fn wake(
    pending: Query<
        Entity,
        (
            Or<(
                With<ReadSpec>,
                With<WriteSpec>,
                With<migration::PendingMigration>,
                With<PendingFileRead>,
                Added<FileReadOutcome>,
                Added<ReadOutcome>,
                Added<WriteOutcome>,
            )>,
            Idle,
        ),
    >,
    wake: Option<Res<JobWake>>,
) {
    if !pending.is_empty()
        && let Some(wake) = wake
    {
        wake.0.wake_by_ref();
    }
}

fn read_file(
    requests: Query<
        (
            Entity,
            &PendingFileRead,
            Option<&FileBytes>,
            Option<&TaskError<FileBytes>>,
        ),
        Without<AsyncIoTask<FileBytes>>,
    >,
    mut commands: Commands,
) {
    for (entity, request, bytes, error) in &requests {
        if let Some(bytes) = bytes {
            commands
                .entity(entity)
                .insert(FileReadOutcome(Ok(bytes.0.clone())))
                .remove::<(PendingFileRead, FileBytes)>();
        } else if let Some(error) = error {
            commands
                .entity(entity)
                .insert(FileReadOutcome(Err(error.to_string())))
                .remove::<(PendingFileRead, TaskError<FileBytes>)>();
        } else {
            let path = request.0.clone();
            commands
                .entity(entity)
                .insert(AsyncIoTask::spawn(async move {
                    BoundedFile::read_following_symlinks_to_string(&path, MAX_CONFIG_READ_BYTES)
                        .map(FileBytes)
                        .map_err(|error| error.to_string())
                }));
        }
    }
}
