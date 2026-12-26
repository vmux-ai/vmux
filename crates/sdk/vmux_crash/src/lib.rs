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
mod storage;

#[vmux_ecs::system_set]
pub enum CrashSet {
    Record,
    Dispatch,
    Apply,
}

#[derive(Resource, Default)]
struct CrashReportSequence(u64);

#[derive(Component)]
struct CrashRuntime;

pub struct CrashPlugin;

impl Plugin for CrashPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CrashJobsPlugin)
            .init_resource::<Clock>()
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
        let world = app.world_mut();
        let runtime = world
            .query_filtered::<Entity, With<CrashRuntime>>()
            .iter(world)
            .next()
            .unwrap_or_else(|| world.spawn((Name::new("Crash runtime"), CrashRuntime)).id());
        if world.query::<&CrashConfig>().iter(world).next().is_none() {
            world.entity_mut(runtime).insert(CrashConfig::default());
        }
        if world
            .query::<&CrashReportFormat>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(CrashReportFormat::default());
        }
        if world
            .query::<&BreadcrumbRing>()
            .iter(world)
            .next()
            .is_none()
        {
            world.entity_mut(runtime).insert(BreadcrumbRing::default());
        }
        if world
            .query::<&PendingCrashReports>()
            .iter(world)
            .next()
            .is_none()
        {
            world
                .entity_mut(runtime)
                .insert(PendingCrashReports::default());
        }
    }
}

fn schedule_startup_scan(
    configs: Query<&CrashConfig>,
    mut requests: MessageWriter<ScanCrashReportsRequest>,
) {
    let Ok(config) = configs.single() else {
        return;
    };
    if config.consent == CrashConsent::Disabled || config.report_dir.as_os_str().is_empty() {
        return;
    }
    requests.write(ScanCrashReportsRequest);
}

fn record_breadcrumb(
    mut requests: MessageReader<RecordBreadcrumbRequest>,
    mut rings: Query<&mut BreadcrumbRing>,
    clock: Res<Clock>,
) {
    let Ok(mut ring) = rings.single_mut() else {
        return;
    };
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
    configs: Query<&CrashConfig>,
    formats: Query<&CrashReportFormat>,
    rings: Query<&BreadcrumbRing>,
    clock: Res<Clock>,
    mut sequence: ResMut<CrashReportSequence>,
    mut commands: Commands,
) {
    let Ok(config) = configs.single() else {
        return;
    };
    let format = formats.single().copied().unwrap_or_default();
    let ring = rings.single().ok();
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
        if report.breadcrumbs.is_empty()
            && let Some(ring) = ring
            && !ring.entries.is_empty()
        {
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
                format,
                report,
            },
        ));
    }
}

fn dispatch_scan(
    mut requests: MessageReader<ScanCrashReportsRequest>,
    configs: Query<&CrashConfig>,
    mut commands: Commands,
) {
    let Ok(config) = configs.single() else {
        return;
    };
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
    configs: Query<&CrashConfig>,
    mut commands: Commands,
) {
    let Ok(config) = configs.single() else {
        return;
    };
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

fn apply_write(
    results: Query<
        (
            Entity,
            Option<&WriteReportOutcome>,
            Option<&BlockingTaskFailed<WriteReportOutcome>>,
        ),
        (
            With<WriteReportOp>,
            Or<(
                With<WriteReportOutcome>,
                With<BlockingTaskFailed<WriteReportOutcome>>,
            )>,
        ),
    >,
    configs: Query<&CrashConfig>,
    mut pending: Query<&mut PendingCrashReports>,
    mut persisted: MessageWriter<CrashReportPersisted>,
    mut uploads: MessageWriter<CrashUploadRequested>,
    mut commands: Commands,
) {
    let consent = configs
        .single()
        .map_or(CrashConsent::Disabled, |c| c.consent);
    let mut pending = pending.single_mut().ok();
    for (entity, outcome, _failed) in &results {
        if let Some(WriteReportOutcome(Ok(written))) = outcome {
            if let Some(pending) = pending.as_deref_mut() {
                pending.reports = written.retained_reports.clone();
            }
            persisted.write(CrashReportPersisted {
                report_id: written.report_id.clone(),
                path: written.path.clone(),
            });
            if consent == CrashConsent::OptInUpload {
                uploads.write(CrashUploadRequested {
                    report_id: written.report_id.clone(),
                });
            }
        }
        commands.entity(entity).try_despawn();
    }
}

fn apply_scan(
    results: Query<
        (
            Entity,
            Option<&ScanReportsOutcome>,
            Option<&BlockingTaskFailed<ScanReportsOutcome>>,
        ),
        (
            With<ScanReportsOp>,
            Or<(
                With<ScanReportsOutcome>,
                With<BlockingTaskFailed<ScanReportsOutcome>>,
            )>,
        ),
    >,
    configs: Query<&CrashConfig>,
    mut pending: Query<&mut PendingCrashReports>,
    mut discovered: MessageWriter<CrashReportsDiscovered>,
    mut uploads: MessageWriter<CrashUploadRequested>,
    mut commands: Commands,
) {
    let consent = configs
        .single()
        .map_or(CrashConsent::Disabled, |c| c.consent);
    let mut pending = pending.single_mut().ok();
    for (entity, outcome, _failed) in &results {
        if let Some(ScanReportsOutcome(Ok(scanned))) = outcome {
            let count = scanned.reports.len();
            if consent == CrashConsent::OptInUpload {
                for summary in &scanned.reports {
                    uploads.write(CrashUploadRequested {
                        report_id: summary.report_id.clone(),
                    });
                }
            }
            if let Some(pending) = pending.as_deref_mut() {
                pending.reports = scanned.reports.clone();
            }
            discovered.write(CrashReportsDiscovered { count });
        }
        commands.entity(entity).try_despawn();
    }
}

fn apply_purge(
    results: Query<
        (
            Entity,
            Option<&PurgeReportsOutcome>,
            Option<&BlockingTaskFailed<PurgeReportsOutcome>>,
        ),
        (
            With<PurgeReportsOp>,
            Or<(
                With<PurgeReportsOutcome>,
                With<BlockingTaskFailed<PurgeReportsOutcome>>,
            )>,
        ),
    >,
    mut pending: Query<&mut PendingCrashReports>,
    mut commands: Commands,
) {
    let mut pending = pending.single_mut().ok();
    for (entity, outcome, _failed) in &results {
        if let Some(PurgeReportsOutcome(Ok(_))) = outcome
            && let Some(pending) = pending.as_deref_mut()
        {
            pending.reports.clear();
        }
        commands.entity(entity).try_despawn();
    }
}
