use std::task::Waker;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    CancelToken, JobSet, JobWake, Lane, WorkerRuntime, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};
use vmux_path::BoundedRegular;

use super::package::{DownloadedInstall, InstallOutput, PackageInstaller, ResolvedInstall};

pub(super) struct InstallJobsPlugin;

impl Plugin for InstallJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<DownloadOutcome>::default(),
            WorkerTaskPlugin::<UnpackOutcome>::default(),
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
pub(super) struct DownloadProgressChannel(pub(super) ChannelReceiver<DownloadProgress>);

#[derive(Clone, Copy)]
pub(super) struct DownloadProgress {
    pub(super) received: u64,
    pub(super) total: Option<u64>,
}

#[derive(Component, Clone)]
pub(super) struct PendingDownload {
    pub(super) install: ResolvedInstall,
    pub(super) progress: ChannelSender<DownloadProgress>,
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

fn submit_download(
    pending: Populated<
        (Entity, &PendingDownload, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<DownloadOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingDownload>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Long,
            move |cancel: CancelToken| {
                let result = DownloadedInstall::try_from((
                    job.install,
                    |received, total| {
                        if job
                            .progress
                            .send(DownloadProgress { received, total })
                            .is_ok()
                            && let Some(wake) = &job.wake
                        {
                            wake.wake_by_ref();
                        }
                    },
                    &cancel,
                ));
                DownloadOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingDownload>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_unpack(
    pending: Populated<
        (Entity, &PendingUnpack, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<UnpackOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<PendingUnpack>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| {
                    if job.expected_id != job.downloaded.id
                        || job.expected_profile != job.downloaded.profile
                    {
                        return Err("downloaded extension context changed".into());
                    }
                    let bytes = Vec::<u8>::try_from(BoundedRegular(
                        job.downloaded.crx_path.as_ref(),
                        200 * 1024 * 1024,
                    ))
                    .map_err(|error| error.to_string())?;
                    InstallOutput::try_from((
                        PackageInstaller {
                            id: job.expected_id,
                            profile: job.expected_profile,
                            staging: job.downloaded.staging,
                        },
                        bytes,
                    ))
                })();
                UnpackOutcome(result)
            },
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PendingUnpack>()
                .try_insert(OperationState::Running);
        }
    }
}
