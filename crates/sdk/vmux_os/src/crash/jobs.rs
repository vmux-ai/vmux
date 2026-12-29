use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{
    BlockingRuntime, BlockingTaskPlugin, BlockingTaskRunning, BlockingTaskSpawned, JobSet, JobWake,
    Lane,
};

use super::model::{CrashReport, CrashReportFormat, CrashReportSummary};

pub(super) struct CrashJobsPlugin;

impl Plugin for CrashJobsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            BlockingTaskPlugin::<WriteReportOutcome>::default(),
            BlockingTaskPlugin::<ScanReportsOutcome>::default(),
            BlockingTaskPlugin::<PurgeReportsOutcome>::default(),
        ))
        .add_systems(
            Update,
            (
                submit_write.run_if(any_with_component::<WriteReportJob>),
                submit_scan.run_if(any_with_component::<ScanReportsJob>),
                submit_purge.run_if(any_with_component::<PurgeReportsJob>),
            )
                .in_set(JobSet::Submit),
        );
    }
}

#[derive(Component)]
pub(super) struct WriteReportOp;

#[derive(Component)]
pub(super) struct ScanReportsOp;

#[derive(Component)]
pub(super) struct PurgeReportsOp;

#[derive(Component, Clone, Debug)]
pub(crate) struct WriteReportJob {
    pub(crate) report_dir: PathBuf,
    pub(crate) max_retained_reports: usize,
    pub(crate) format: CrashReportFormat,
    pub(crate) report: CrashReport,
}

#[derive(Clone, Debug)]
pub(crate) struct WrittenReport {
    pub(crate) report_id: String,
    pub(crate) path: PathBuf,
    pub(crate) retained_reports: Vec<CrashReportSummary>,
}

#[derive(Component, Clone, Debug)]
pub(super) struct WriteReportOutcome(pub(super) Result<WrittenReport, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct ScanReportsJob {
    pub(crate) report_dir: PathBuf,
    pub(crate) max_retained_reports: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct ScannedReports {
    pub(crate) reports: Vec<CrashReportSummary>,
}

#[derive(Component, Clone, Debug)]
pub(super) struct ScanReportsOutcome(pub(super) Result<ScannedReports, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct PurgeReportsJob {
    pub(crate) report_dir: PathBuf,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PurgedReports;

#[derive(Component, Clone, Debug)]
pub(super) struct PurgeReportsOutcome(pub(super) Result<PurgedReports, String>);

fn submit_write(
    pending: Query<
        (Entity, &WriteReportJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<WriteReportOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| WriteReportOutcome(WrittenReport::try_from(job)),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<WriteReportJob>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_scan(
    pending: Query<
        (Entity, &ScanReportsJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ScanReportsOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| ScanReportsOutcome(ScannedReports::try_from(job)),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<ScanReportsJob>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_purge(
    pending: Query<
        (Entity, &PurgeReportsJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<PurgeReportsOutcome>>,
        ),
    >,
    runtime: Res<BlockingRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if BlockingTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| PurgeReportsOutcome(PurgedReports::try_from(job)),
        ))
        .0
        {
            commands
                .entity(entity)
                .try_remove::<PurgeReportsJob>()
                .try_insert(OperationState::Running);
        }
    }
}
