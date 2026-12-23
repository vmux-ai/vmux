use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;
use vmux_ecs::time::Clock;
use vmux_job::{BlockingTaskFailed, JobSet};

pub use model::{
    BreadcrumbRing, CrashBreadcrumb, CrashConfig, CrashConsent, CrashReport, CrashReportFormat,
    CrashReportPersisted, CrashReportSummary, CrashReportsDiscovered, CrashUploadRequested,
    DEFAULT_MAX_BREADCRUMBS, DEFAULT_MAX_RETAINED_REPORTS, EncodedCrashReport, HomeScrubInput,
    PendingCrashReports, PurgeCrashReportsRequest, RecordBreadcrumbRequest,
    ScanCrashReportsRequest, ScrubbedCrashReport, ScrubbedText, WriteCrashReportRequest,
};

use jobs::{
    CrashJobsPlugin, PurgeReportsJob, PurgeReportsOp, PurgeReportsOutcome, ScanReportsJob,
    ScanReportsOp, ScanReportsOutcome, WriteReportJob, WriteReportOp, WriteReportOutcome,
};

mod jobs;
mod model;

#[vmux_ecs::system_set]
pub enum CrashSet {
    Record,
    Dispatch,
    Apply,
}

#[derive(Resource, Default)]
struct CrashReportSequence(u64);

pub struct CrashPlugin;

impl Plugin for CrashPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CrashJobsPlugin)
            .init_resource::<Clock>()
            .init_resource::<CrashConfig>()
            .init_resource::<CrashReportFormat>()
            .init_resource::<BreadcrumbRing>()
            .init_resource::<PendingCrashReports>()
            .init_resource::<CrashReportSequence>()
            .add_message::<RecordBreadcrumbRequest>()
            .add_message::<ScanCrashReportsRequest>()
            .add_message::<CrashReportsDiscovered>()
            .add_message::<WriteCrashReportRequest>()
            .add_message::<CrashReportPersisted>()
            .add_message::<PurgeCrashReportsRequest>()
            .add_message::<CrashUploadRequested>()
            .configure_sets(
                Update,
                (CrashSet::Record, CrashSet::Dispatch)
                    .chain()
                    .before(JobSet::Submit),
            )
            .configure_sets(Update, CrashSet::Apply.in_set(JobSet::Apply))
            .add_systems(Startup, schedule_startup_scan)
            .add_systems(Update, record_breadcrumb.in_set(CrashSet::Record))
            .add_systems(
                Update,
                (dispatch_write, dispatch_scan, dispatch_purge).in_set(CrashSet::Dispatch),
            )
            .add_systems(
                Update,
                (apply_write, apply_scan, apply_purge).in_set(CrashSet::Apply),
            );
    }
}

fn schedule_startup_scan(
    config: Res<CrashConfig>,
    mut requests: MessageWriter<ScanCrashReportsRequest>,
) {
    if config.consent == CrashConsent::Disabled || config.report_dir.as_os_str().is_empty() {
        return;
    }
    requests.write(ScanCrashReportsRequest);
}

fn record_breadcrumb(
    mut requests: MessageReader<RecordBreadcrumbRequest>,
    mut ring: ResMut<BreadcrumbRing>,
    clock: Res<Clock>,
) {
    let timestamp_unix_secs = u64::try_from(clock.unix_millis().max(0)).unwrap_or(0) / 1_000;
    for request in requests.read() {
        if ring.max_entries == 0 {
            ring.entries.clear();
            continue;
        }
        ring.entries.push_back(CrashBreadcrumb {
            category: request.category.clone(),
            message: request.message.clone(),
            timestamp_unix_secs,
        });
        while ring.entries.len() > ring.max_entries {
            ring.entries.pop_front();
        }
    }
}

fn dispatch_write(
    mut requests: MessageReader<WriteCrashReportRequest>,
    config: Res<CrashConfig>,
    format: Res<CrashReportFormat>,
    ring: Res<BreadcrumbRing>,
    clock: Res<Clock>,
    mut sequence: ResMut<CrashReportSequence>,
    mut commands: Commands,
) {
    let now_secs = u64::try_from(clock.unix_millis().max(0)).unwrap_or(0) / 1_000;
    for request in requests.read() {
        if config.consent == CrashConsent::Disabled || config.report_dir.as_os_str().is_empty() {
            continue;
        }
        let mut report = request.report.clone();
        if report.app_name.is_empty() {
            report.app_name = config.app_name.clone();
        }
        if report.app_version.is_empty() {
            report.app_version = config.app_version.clone();
        }
        if report.os.is_empty() {
            report.os = std::env::consts::OS.to_string();
        }
        if report.arch.is_empty() {
            report.arch = std::env::consts::ARCH.to_string();
        }
        if report.timestamp_unix_secs == 0 {
            report.timestamp_unix_secs = now_secs;
        }
        if report.breadcrumbs.is_empty() && !ring.entries.is_empty() {
            report.breadcrumbs = ring.entries.iter().cloned().collect();
        }
        if report.report_id.is_empty() {
            sequence.0 = sequence.0.wrapping_add(1);
            report.report_id = format!("report-{}-{}", report.timestamp_unix_secs, sequence.0);
        }
        commands.spawn((
            OperationBundle::named("crash-write"),
            WriteReportOp,
            WriteReportJob {
                report_dir: config.report_dir.clone(),
                max_retained_reports: config.max_retained_reports,
                format: *format,
                report,
            },
        ));
    }
}

fn dispatch_scan(
    mut requests: MessageReader<ScanCrashReportsRequest>,
    config: Res<CrashConfig>,
    mut commands: Commands,
) {
    let mut requested = false;
    for _ in requests.read() {
        requested = true;
    }
    if !requested || config.report_dir.as_os_str().is_empty() {
        return;
    }
    commands.spawn((
        OperationBundle::named("crash-scan"),
        ScanReportsOp,
        ScanReportsJob {
            report_dir: config.report_dir.clone(),
            max_retained_reports: config.max_retained_reports,
        },
    ));
}

fn dispatch_purge(
    mut requests: MessageReader<PurgeCrashReportsRequest>,
    config: Res<CrashConfig>,
    mut commands: Commands,
) {
    let mut requested = false;
    for _ in requests.read() {
        requested = true;
    }
    if !requested || config.report_dir.as_os_str().is_empty() {
        return;
    }
    commands.spawn((
        OperationBundle::named("crash-purge"),
        PurgeReportsOp,
        PurgeReportsJob {
            report_dir: config.report_dir.clone(),
        },
    ));
}

type CompletedWrites<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static WriteReportOutcome>,
        Option<&'static BlockingTaskFailed<WriteReportOutcome>>,
    ),
    (
        With<WriteReportOp>,
        Or<(
            With<WriteReportOutcome>,
            With<BlockingTaskFailed<WriteReportOutcome>>,
        )>,
    ),
>;

type CompletedScans<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static ScanReportsOutcome>,
        Option<&'static BlockingTaskFailed<ScanReportsOutcome>>,
    ),
    (
        With<ScanReportsOp>,
        Or<(
            With<ScanReportsOutcome>,
            With<BlockingTaskFailed<ScanReportsOutcome>>,
        )>,
    ),
>;

type CompletedPurges<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Option<&'static PurgeReportsOutcome>,
        Option<&'static BlockingTaskFailed<PurgeReportsOutcome>>,
    ),
    (
        With<PurgeReportsOp>,
        Or<(
            With<PurgeReportsOutcome>,
            With<BlockingTaskFailed<PurgeReportsOutcome>>,
        )>,
    ),
>;

fn apply_write(
    results: CompletedWrites,
    config: Res<CrashConfig>,
    mut pending: ResMut<PendingCrashReports>,
    mut persisted: MessageWriter<CrashReportPersisted>,
    mut uploads: MessageWriter<CrashUploadRequested>,
    mut commands: Commands,
) {
    for (entity, outcome, _failed) in &results {
        if let Some(WriteReportOutcome(Ok(written))) = outcome {
            pending.reports = written.retained_reports.clone();
            persisted.write(CrashReportPersisted {
                report_id: written.report_id.clone(),
                path: written.path.clone(),
            });
            if config.consent == CrashConsent::OptInUpload {
                uploads.write(CrashUploadRequested {
                    report_id: written.report_id.clone(),
                });
            }
        }
        commands.entity(entity).try_despawn();
    }
}

fn apply_scan(
    results: CompletedScans,
    config: Res<CrashConfig>,
    mut pending: ResMut<PendingCrashReports>,
    mut discovered: MessageWriter<CrashReportsDiscovered>,
    mut uploads: MessageWriter<CrashUploadRequested>,
    mut commands: Commands,
) {
    for (entity, outcome, _failed) in &results {
        if let Some(ScanReportsOutcome(Ok(scanned))) = outcome {
            let count = scanned.reports.len();
            if config.consent == CrashConsent::OptInUpload {
                for summary in &scanned.reports {
                    uploads.write(CrashUploadRequested {
                        report_id: summary.report_id.clone(),
                    });
                }
            }
            pending.reports = scanned.reports.clone();
            discovered.write(CrashReportsDiscovered { count });
        }
        commands.entity(entity).try_despawn();
    }
}

fn apply_purge(
    results: CompletedPurges,
    mut pending: ResMut<PendingCrashReports>,
    mut commands: Commands,
) {
    for (entity, outcome, _failed) in &results {
        if let Some(PurgeReportsOutcome(Ok(_))) = outcome {
            pending.reports.clear();
        }
        commands.entity(entity).try_despawn();
    }
}
