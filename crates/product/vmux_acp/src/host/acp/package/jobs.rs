use std::io;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, CancelToken,
    JobSet, JobWake, Lane,
};
pub(crate) use vmux_os::installer::install_io::{
    Download, DownloadOutcome, Extract, ExtractOutcome, MakeExecutable, MakeExecutableOutcome,
    Remove, RemoveOutcome, Transferred, Unlink, UnlinkOutcome, WriteReceipt, WriteReceiptOutcome,
};
pub(crate) use vmux_os::installer::temporary::{
    CloseTemporary as CloseStaging, CloseTemporaryOutcome as CloseStagingOutcome,
    CreateTemporary as CreateStaging, CreateTemporaryOutcome as CreateStagingOutcome,
    TemporaryDirectory as Staging, TemporaryTransfer as StagingTransfer,
};

use vmux_path::EntryMetadata;

pub(crate) struct PackageJobsPlugin;

impl Plugin for PackageJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<FileExistsOutcome>::default())
            .add_systems(Update, submit_exists.in_set(JobSet::Submit));
    }
}

#[derive(Component, Clone)]
pub(crate) struct Exists {
    pub(crate) path: PathBuf,
}

#[derive(Component)]
pub(crate) struct FileExistsOutcome(pub(crate) Result<FileExists, String>);

#[derive(Clone, Copy)]
pub(crate) struct FileExists(pub(crate) bool);

fn submit_exists(
    pending: Populated<
        (Entity, &Exists, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<FileExistsOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, request, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let path = request.path.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |cancel: CancelToken| {
                let outcome = if cancel.is_canceled() {
                    Err("ACP file observation canceled".into())
                } else {
                    match EntryMetadata::try_from(path.as_path()) {
                        Ok(EntryMetadata(metadata)) => Ok(FileExists(metadata.is_file())),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => {
                            Ok(FileExists(false))
                        }
                        Err(error) => Err(error.to_string()),
                    }
                };
                FileExistsOutcome(outcome)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<Exists>()
                .try_insert(OperationState::Running);
        }
    }
}
