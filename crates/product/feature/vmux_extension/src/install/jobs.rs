use std::task::Waker;

use bevy::prelude::*;
use crossbeam_channel::{Receiver, Sender};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};
use vmux_path::BoundedFile;

use super::package::{DownloadedInstall, InstallOutput, PackageInstaller, ResolvedInstall};

pub(super) struct InstallJobsPlugin;

impl Plugin for InstallJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<DownloadOutcome>::default(),
            BlockingTaskPlugin::<UnpackOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_download.run_if(any_with_component::<PendingDownload>),
                submit_unpack.run_if(any_with_component::<PendingUnpack>),
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component)]
pub(super) struct DownloadProgressChannel(pub(super) Receiver<DownloadProgress>);

#[derive(Clone, Copy)]
pub(super) struct DownloadProgress {
    pub(super) received: u64,
    pub(super) total: Option<u64>,
}

#[derive(Component, Clone)]
pub(super) struct PendingDownload {
    pub(super) install: ResolvedInstall,
    pub(super) progress: Sender<DownloadProgress>,
    pub(super) wake: Option<Waker>,
}

#[derive(Component)]
pub(super) struct DownloadOutcome(pub(super) Result<DownloadedInstall, String>);

#[derive(Component, Clone)]
pub(super) struct PendingUnpack {
    pub(super) downloaded: DownloadedInstall,
    pub(super) expected_id: String,
    pub(super) expected_profile: String,
}

#[derive(Component)]
pub(super) struct UnpackOutcome(pub(super) Result<InstallOutput, String>);

type PendingDownloadQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingDownload, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<DownloadOutcome>>,
    ),
>;

type PendingUnpackQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PendingUnpack, &'static OperationState),
    (With<Operation>, Without<BlockingTaskRunning<UnpackOutcome>>),
>;

fn submit_download(
    pending: PendingDownloadQuery,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingDownload>();
            continue;
        }
        let job = job.clone();
        if submit.spawn_with_cancel(entity, Lane::Long, move |cancel| {
            let result = job.install.download(
                |received, total| {
                    if job
                        .progress
                        .try_send(DownloadProgress { received, total })
                        .is_ok()
                        && let Some(wake) = &job.wake
                    {
                        wake.wake_by_ref();
                    }
                },
                &cancel,
            );
            DownloadOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingDownload>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_unpack(pending: PendingUnpackQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingUnpack>();
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| {
                if job.expected_id != job.downloaded.id
                    || job.expected_profile != job.downloaded.profile
                {
                    return Err("downloaded extension context changed".into());
                }
                let bytes = BoundedFile::read_regular(&job.downloaded.crx_path, 200 * 1024 * 1024)
                    .map_err(|error| error.to_string())?;
                PackageInstaller {
                    id: job.expected_id,
                    profile: job.expected_profile,
                    staging: job.downloaded.staging,
                }
                .unpack(bytes)
            })();
            UnpackOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PendingUnpack>()
                .try_insert(OperationState::Running);
        }
    }
}
