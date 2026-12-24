use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{Operation, OperationState};
use vmux_job::{BlockingSubmit, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane};
use vmux_path::{AtomicFile, BoundedFile};

use crate::model::{
    CrashReport, CrashReportFormat, CrashReportSummary, EncodedCrashReport, ScrubbedCrashReport,
};

const MAX_CRASH_REPORT_BYTES: u64 = 4 * 1024 * 1024;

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

type PendingWriteQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static WriteReportJob, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<WriteReportOutcome>>,
    ),
>;

type PendingScanQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ScanReportsJob, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<ScanReportsOutcome>>,
    ),
>;

type PendingPurgeQuery<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static PurgeReportsJob, &'static OperationState),
    (
        With<Operation>,
        Without<BlockingTaskRunning<PurgeReportsOutcome>>,
    ),
>;

fn submit_write(pending: PendingWriteQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<WrittenReport, String> {
                let home_dir = std::env::var("HOME")
                    .ok()
                    .filter(|value| !value.is_empty())
                    .or_else(|| {
                        std::env::var("USERPROFILE")
                            .ok()
                            .filter(|value| !value.is_empty())
                    });
                let scrubbed = ScrubbedCrashReport::from((job.report, home_dir.as_deref())).0;
                let encoded = EncodedCrashReport::try_from((&scrubbed, job.format))?;
                std::fs::create_dir_all(&job.report_dir).map_err(|error| error.to_string())?;
                let mut safe_id = String::with_capacity(scrubbed.report_id.len());
                for ch in scrubbed.report_id.chars() {
                    if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                        safe_id.push(ch);
                    } else {
                        safe_id.push('_');
                    }
                }
                if safe_id.is_empty() {
                    safe_id.push_str("crash");
                }
                let ext = match job.format {
                    CrashReportFormat::Json => "json",
                    CrashReportFormat::Ron => "ron",
                };
                let path = job.report_dir.join(format!("{safe_id}.{ext}"));
                AtomicFile::write_private(&path, encoded.payload.as_bytes())
                    .map_err(|error| error.to_string())?;
                let entries =
                    std::fs::read_dir(&job.report_dir).map_err(|error| error.to_string())?;
                let mut summaries = Vec::new();
                for entry in entries.flatten() {
                    let entry_path = entry.path();
                    let format = match entry_path.extension().and_then(|ext| ext.to_str()) {
                        Some("json") => CrashReportFormat::Json,
                        Some("ron") => CrashReportFormat::Ron,
                        _ => continue,
                    };
                    let Ok(payload) =
                        BoundedFile::read_regular_to_string(&entry_path, MAX_CRASH_REPORT_BYTES)
                    else {
                        continue;
                    };
                    let encoded = EncodedCrashReport { format, payload };
                    let Ok(report) = CrashReport::try_from(&encoded) else {
                        continue;
                    };
                    summaries.push(CrashReportSummary {
                        report_id: report.report_id,
                        path: entry_path,
                        app_name: report.app_name,
                        app_version: report.app_version,
                        message: report.message,
                        timestamp_unix_secs: report.timestamp_unix_secs,
                    });
                }
                summaries.sort_by(|left, right| {
                    right
                        .timestamp_unix_secs
                        .cmp(&left.timestamp_unix_secs)
                        .then_with(|| right.report_id.cmp(&left.report_id))
                        .then_with(|| right.path.cmp(&left.path))
                });
                if summaries.len() > job.max_retained_reports {
                    for evicted in summaries.drain(job.max_retained_reports..) {
                        let _ = std::fs::remove_file(&evicted.path);
                    }
                }
                Ok(WrittenReport {
                    report_id: scrubbed.report_id,
                    path,
                    retained_reports: summaries,
                })
            })();
            WriteReportOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<WriteReportJob>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_scan(pending: PendingScanQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<ScannedReports, String> {
                if !job.report_dir.exists() {
                    return Ok(ScannedReports {
                        reports: Vec::new(),
                    });
                }
                let entries =
                    std::fs::read_dir(&job.report_dir).map_err(|error| error.to_string())?;
                let mut summaries = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    let format = match path.extension().and_then(|ext| ext.to_str()) {
                        Some("json") => CrashReportFormat::Json,
                        Some("ron") => CrashReportFormat::Ron,
                        _ => continue,
                    };
                    let Ok(payload) =
                        BoundedFile::read_regular_to_string(&path, MAX_CRASH_REPORT_BYTES)
                    else {
                        continue;
                    };
                    let encoded = EncodedCrashReport { format, payload };
                    let Ok(report) = CrashReport::try_from(&encoded) else {
                        continue;
                    };
                    summaries.push(CrashReportSummary {
                        report_id: report.report_id,
                        path,
                        app_name: report.app_name,
                        app_version: report.app_version,
                        message: report.message,
                        timestamp_unix_secs: report.timestamp_unix_secs,
                    });
                }
                summaries.sort_by(|left, right| {
                    right
                        .timestamp_unix_secs
                        .cmp(&left.timestamp_unix_secs)
                        .then_with(|| right.report_id.cmp(&left.report_id))
                        .then_with(|| right.path.cmp(&left.path))
                });
                if summaries.len() > job.max_retained_reports {
                    for evicted in summaries.drain(job.max_retained_reports..) {
                        let _ = std::fs::remove_file(&evicted.path);
                    }
                }
                Ok(ScannedReports { reports: summaries })
            })();
            ScanReportsOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<ScanReportsJob>()
                .try_insert(OperationState::Running);
        }
    }
}

fn submit_purge(pending: PendingPurgeQuery, mut submit: BlockingSubmit, mut commands: Commands) {
    for (entity, job, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<PurgedReports, String> {
                if !job.report_dir.exists() {
                    return Ok(PurgedReports);
                }
                let entries =
                    std::fs::read_dir(&job.report_dir).map_err(|error| error.to_string())?;
                for entry in entries.flatten() {
                    let path = entry.path();
                    let is_report = matches!(
                        path.extension().and_then(|ext| ext.to_str()),
                        Some("json" | "ron")
                    );
                    if !is_report {
                        continue;
                    }
                    if let Ok(meta) = std::fs::symlink_metadata(&path)
                        && !meta.file_type().is_symlink()
                        && meta.file_type().is_file()
                    {
                        let _ = std::fs::remove_file(&path);
                    }
                }
                Ok(PurgedReports)
            })();
            PurgeReportsOutcome(result)
        }) {
            commands
                .entity(entity)
                .try_remove::<PurgeReportsJob>()
                .try_insert(OperationState::Running);
        }
    }
}
