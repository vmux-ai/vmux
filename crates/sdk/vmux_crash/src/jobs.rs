use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};

use crate::model::{CrashReport, CrashReportFormat, CrashReportSummary};
use crate::storage::reports::CrashReportStore;

pub(crate) struct CrashJobsPlugin;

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
pub(crate) struct WriteReportOp;

#[derive(Component)]
pub(crate) struct ScanReportsOp;

#[derive(Component)]
pub(crate) struct PurgeReportsOp;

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
pub(crate) struct WriteReportOutcome(pub(crate) Result<WrittenReport, String>);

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
pub(crate) struct ScanReportsOutcome(pub(crate) Result<ScannedReports, String>);

#[derive(Component, Clone, Debug)]
pub(crate) struct PurgeReportsJob {
    pub(crate) report_dir: PathBuf,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PurgedReports;

#[derive(Component, Clone, Debug)]
pub(crate) struct PurgeReportsOutcome(pub(crate) Result<PurgedReports, String>);

fn submit_write(
    pending: Query<
        (Entity, &WriteReportJob, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<WriteReportOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = CrashReportStore(&job.report_dir).write(
                job.max_retained_reports,
                job.format,
                job.report,
            );
            WriteReportOutcome(result)
        }) {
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = CrashReportStore(&job.report_dir).scan(job.max_retained_reports);
            ScanReportsOutcome(result)
        }) {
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
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = CrashReportStore(&job.report_dir).purge();
            PurgeReportsOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PurgeReportsJob>()
                .try_insert(OperationState::Running);
        }
    }
}
