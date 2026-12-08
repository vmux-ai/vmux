use bevy::prelude::*;
use vmux_ecs::{IoTask, IoTaskPlugin, IoTaskSet, JobWake};

use crate::driver;
use crate::{ToolStore, ToolsManifest};
pub(crate) use file::{FileReadRequest, FileReadResult};
pub(crate) use read::{ReadRequest, ReadResult};
pub(crate) use write::{
    BrewfileTemplate, ManifestOnly, ManifestReceipt, ManifestReceiptOps, WriteRequest, WriteResult,
};

mod file;
mod migration;
mod read;
#[cfg(test)]
mod tests;
mod write;

pub(crate) struct StoragePlugin;

impl Plugin for StoragePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_runner::WinitWakePlugin,
            IoTaskPlugin::<(
                StoreLease,
                driver::Probe,
                driver::Moved,
                driver::ManifestBytes,
                driver::Brewfile,
                driver::ManifestWritten,
                driver::BrewfileWritten,
                file::FileBytes,
            )>::default(),
            file::FileReadPlugin,
            migration::MigrationPlugin,
            read::ReadPlugin,
            write::WritePlugin,
        ))
        .configure_sets(Update, IoTaskSet::all().before(admit))
        .configure_sets(
            Update,
            (read::ReadSet, write::WriteSet).after(crate::ToolTaskSet::Start),
        )
        .add_systems(Update, admit.before(read::ReadSet).before(write::WriteSet))
        .add_systems(PostUpdate, wake);
    }
}

#[derive(Component, Clone)]
pub(crate) struct StoreLease {
    pub(crate) _lease: crate::manifest::Lease,
}

#[derive(Component)]
struct AcquiredLease;

#[derive(Component)]
struct Reading;

#[derive(Component)]
struct Writing;

#[derive(Component)]
struct RetainedHere;

type Idle = (
    Without<IoTask<StoreLease>>,
    Without<IoTask<driver::Probe>>,
    Without<IoTask<driver::Moved>>,
    Without<IoTask<driver::ManifestBytes>>,
    Without<IoTask<driver::Brewfile>>,
    Without<IoTask<driver::ManifestWritten>>,
    Without<IoTask<driver::BrewfileWritten>>,
    Without<IoTask<file::FileBytes>>,
);

#[derive(Component)]
struct Failure(String);

fn admit(
    requests: Query<(
        Entity,
        Option<&ReadRequest>,
        Option<&WriteRequest>,
        Has<Reading>,
        Has<Writing>,
        Has<ToolStore>,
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
                    .remove::<ReadRequest>()
                    .insert(ReadResult(Err("tool store is unavailable".into())));
            }
            if write.is_some() {
                commands
                    .entity(entity)
                    .remove::<WriteRequest>()
                    .insert(WriteResult(Err("tool store is unavailable".into())));
            }
        } else if read.is_some() && write.is_some() {
            if !reading {
                commands
                    .entity(entity)
                    .remove::<ReadRequest>()
                    .insert(ReadResult(Err(
                        "another storage request is already pending".into(),
                    )));
            }
            if !writing {
                commands
                    .entity(entity)
                    .remove::<WriteRequest>()
                    .insert(WriteResult(Err(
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
                With<ReadRequest>,
                With<WriteRequest>,
                With<migration::MigrationRequest>,
                With<FileReadRequest>,
                Added<FileReadResult>,
                Added<ReadResult>,
                Added<WriteResult>,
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
