#![cfg(feature = "crash")]

use std::env;
use std::fs;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use tempfile::TempDir;
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_job::JobsPlugin;
use vmux_os::crash::{
    BreadcrumbRing, CrashBreadcrumb, CrashConfig, CrashConsent, CrashPlugin, CrashReport,
    CrashReportFormat, CrashReportPersisted, CrashReportsDiscovered, CrashUploadRequested,
    EncodedCrashReport, HomeScrubInput, PendingCrashReports, PurgeCrashReportsRequest,
    RecordBreadcrumbRequest, ScanCrashReportsRequest, ScrubbedCrashReport, ScrubbedText,
    WriteCrashReportRequest,
};

#[derive(Resource, Default)]
struct RecordedEvents {
    discovered: Vec<CrashReportsDiscovered>,
    persisted: Vec<CrashReportPersisted>,
    uploads: Vec<CrashUploadRequested>,
}

fn record_events(
    mut discovered: MessageReader<CrashReportsDiscovered>,
    mut persisted: MessageReader<CrashReportPersisted>,
    mut uploads: MessageReader<CrashUploadRequested>,
    mut out: ResMut<RecordedEvents>,
) {
    out.discovered.extend(discovered.read().copied());
    out.persisted.extend(persisted.read().cloned());
    out.uploads.extend(uploads.read().cloned());
}

fn test_app(dir: &Path, max_retained_reports: usize, consent: CrashConsent) -> App {
    let mut app = App::new();
    app.insert_resource(Clock::from(1_700_000_000_000))
        .init_resource::<RecordedEvents>()
        .add_plugins((JobsPlugin, CrashPlugin))
        .add_systems(Update, record_events);
    let world = app.world_mut();
    *world.query::<&mut CrashConfig>().single_mut(world).unwrap() = CrashConfig {
        app_name: "vmux-test".to_string(),
        app_version: "1.2.3".to_string(),
        report_dir: dir.to_path_buf(),
        max_retained_reports,
        consent,
    };
    app
}

fn pending_reports(app: &mut App) -> PendingCrashReports {
    let world = app.world_mut();
    world
        .query::<&PendingCrashReports>()
        .single(world)
        .unwrap()
        .clone()
}

fn wait_until(app: &mut App, mut predicate: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if predicate(app) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for ECS state");
        thread::sleep(Duration::from_millis(2));
    }
}

fn sample_report(id: &str, message: &str, timestamp_unix_secs: u64) -> CrashReport {
    CrashReport {
        report_id: id.to_string(),
        app_name: "vmux-test".to_string(),
        app_version: "1.2.3".to_string(),
        os: "macos".to_string(),
        arch: "aarch64".to_string(),
        message: message.to_string(),
        location: Some("crates/demo/src/main.rs:10:5".to_string()),
        backtrace: None,
        breadcrumbs: Vec::new(),
        timestamp_unix_secs,
    }
}

#[test]
fn breadcrumb_ring_enforces_max_entries_bound_with_clock_timestamps() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 8, CrashConsent::LocalOnly);
    let world = app.world_mut();
    world
        .query::<&mut BreadcrumbRing>()
        .single_mut(world)
        .unwrap()
        .max_entries = 3;

    for index in 0..5 {
        let _ = ClockAdvanced::from((app.world_mut().resource::<Clock>(), Duration::from_secs(10)));
        app.world_mut().write_message(RecordBreadcrumbRequest {
            category: "ui".to_string(),
            message: format!("event-{index}"),
        });
        app.update();
    }

    let world = app.world_mut();
    let ring = world
        .query::<&BreadcrumbRing>()
        .single(world)
        .unwrap()
        .clone();
    let messages: Vec<&str> = ring
        .entries
        .iter()
        .map(|entry| entry.message.as_str())
        .collect();
    assert_eq!(messages, vec!["event-2", "event-3", "event-4"]);
    assert_eq!(ring.entries[0].timestamp_unix_secs, 1_700_000_030);
    assert_eq!(ring.entries[2].timestamp_unix_secs, 1_700_000_050);
}

#[test]
fn write_persists_json_and_scan_discovers_reports() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 8, CrashConsent::LocalOnly);

    wait_until(&mut app, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
    });
    assert_eq!(
        app.world().resource::<RecordedEvents>().discovered[0].count,
        0
    );

    app.world_mut().write_message(RecordBreadcrumbRequest {
        category: "nav".to_string(),
        message: "opened workspace".to_string(),
    });
    app.world_mut().write_message(WriteCrashReportRequest {
        report: sample_report("crash-001", "unexpected panic", 1_700_000_100),
    });

    wait_until(&mut app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 1
    });

    let persisted = app.world().resource::<RecordedEvents>().persisted[0].clone();
    assert_eq!(persisted.report_id, "crash-001");
    assert!(persisted.path.is_file());
    assert_eq!(
        persisted.path.extension().and_then(|ext| ext.to_str()),
        Some("json")
    );

    let raw = fs::read_to_string(&persisted.path).unwrap();
    let decoded: CrashReport = serde_json::from_str(&raw).unwrap();
    assert_eq!(decoded.report_id, "crash-001");
    assert_eq!(decoded.breadcrumbs.len(), 1);
    assert_eq!(decoded.breadcrumbs[0].message, "opened workspace");

    let mut recovery_app = test_app(temp.path(), 8, CrashConsent::LocalOnly);
    wait_until(&mut recovery_app, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
    });
    assert_eq!(
        recovery_app.world().resource::<RecordedEvents>().discovered[0].count,
        1
    );
    let pending = pending_reports(&mut recovery_app);
    assert_eq!(pending.reports.len(), 1);
    assert_eq!(pending.reports[0].report_id, "crash-001");
    assert_eq!(pending.reports[0].message, "unexpected panic");
}

#[test]
fn ron_format_round_trips_and_is_discovered_by_scan() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 8, CrashConsent::LocalOnly);
    let world = app.world_mut();
    *world
        .query::<&mut CrashReportFormat>()
        .single_mut(world)
        .unwrap() = CrashReportFormat::Ron;

    app.world_mut().write_message(WriteCrashReportRequest {
        report: sample_report("ron-001", "ron panic", 1_700_000_200),
    });
    wait_until(&mut app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 1
    });

    let persisted = app.world().resource::<RecordedEvents>().persisted[0].clone();
    assert_eq!(
        persisted.path.extension().and_then(|ext| ext.to_str()),
        Some("ron")
    );
    let raw = fs::read_to_string(&persisted.path).unwrap();
    let decoded = CrashReport::try_from(&EncodedCrashReport {
        format: CrashReportFormat::Ron,
        payload: raw,
    })
    .unwrap();
    assert_eq!(decoded.report_id, "ron-001");
    assert_eq!(decoded.message, "ron panic");

    app.world_mut()
        .resource_mut::<RecordedEvents>()
        .discovered
        .clear();
    app.world_mut().write_message(ScanCrashReportsRequest);
    wait_until(&mut app, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
    });
    let pending = pending_reports(&mut app);
    assert_eq!(pending.reports.len(), 1);
    assert_eq!(pending.reports[0].report_id, "ron-001");
}

#[test]
fn retention_evicts_oldest_reports_beyond_max_retained_reports() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 2, CrashConsent::LocalOnly);

    for (index, ts) in [(1, 100), (2, 200), (3, 300), (4, 400)] {
        app.world_mut().write_message(WriteCrashReportRequest {
            report: sample_report(&format!("r-{index}"), &format!("panic-{index}"), ts),
        });
        wait_until(&mut app, |app| {
            app.world().resource::<RecordedEvents>().persisted.len() == index
        });
    }

    let pending = pending_reports(&mut app);
    let ids: Vec<&str> = pending
        .reports
        .iter()
        .map(|summary| summary.report_id.as_str())
        .collect();
    assert_eq!(ids, vec!["r-4", "r-3"]);

    let remaining_files: Vec<String> = fs::read_dir(temp.path())
        .unwrap()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    assert_eq!(remaining_files.len(), 2);
    assert!(remaining_files.contains(&"r-3.json".to_string()));
    assert!(remaining_files.contains(&"r-4.json".to_string()));
    assert!(!temp.path().join("r-1.json").exists());
    assert!(!temp.path().join("r-2.json").exists());
}

#[test]
fn home_path_scrubbing_redacts_home_in_unit_and_persisted_reports() {
    let scrubbed = ScrubbedText::from(HomeScrubInput {
        text: "at /Users/alice/projects/vmux/src/lib.rs:42 (not /Users/alice_other/src)",
        home_dir: Some("/Users/alice/"),
    });
    assert_eq!(
        scrubbed.0,
        "at ~/projects/vmux/src/lib.rs:42 (not /Users/alice_other/src)"
    );

    let report = CrashReport {
        report_id: "scrub-unit".to_string(),
        app_name: "vmux".to_string(),
        app_version: "0.1.0".to_string(),
        os: "macos".to_string(),
        arch: "aarch64".to_string(),
        message: "failed reading /Users/alice/.config/secret".to_string(),
        location: Some("/Users/alice/work/app/src/main.rs:7:1".to_string()),
        backtrace: Some("0: /Users/alice/work/app/src/main.rs:7".to_string()),
        breadcrumbs: vec![CrashBreadcrumb {
            category: "fs".to_string(),
            message: "opened /Users/alice/notes.md".to_string(),
            timestamp_unix_secs: 42,
        }],
        timestamp_unix_secs: 42,
    };
    let clean = ScrubbedCrashReport::from((report, Some("/Users/alice"))).0;
    assert_eq!(clean.message, "failed reading ~/.config/secret");
    assert_eq!(
        clean.location.as_deref(),
        Some("~/work/app/src/main.rs:7:1")
    );
    assert_eq!(
        clean.backtrace.as_deref(),
        Some("0: ~/work/app/src/main.rs:7")
    );
    assert_eq!(clean.breadcrumbs[0].message, "opened ~/notes.md");

    let env_home = env::var("HOME")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| {
            env::var("USERPROFILE")
                .ok()
                .filter(|value| !value.is_empty())
        });
    if let Some(home) = env_home {
        let normalized_home = home.trim_end_matches(['/', '\\']);
        if !normalized_home.is_empty() {
            let temp = TempDir::new().unwrap();
            let mut app = test_app(temp.path(), 4, CrashConsent::LocalOnly);
            let mut persisted_report = sample_report(
                "scrub-disk",
                &format!("panic in {normalized_home}/private/repo"),
                1_700_000_500,
            );
            persisted_report.location =
                Some(format!("{normalized_home}/private/repo/src/lib.rs:9:3"));
            persisted_report.backtrace = Some(format!(
                "frame 0: {normalized_home}/private/repo/src/lib.rs"
            ));

            app.world_mut().write_message(WriteCrashReportRequest {
                report: persisted_report,
            });
            wait_until(&mut app, |app| {
                app.world().resource::<RecordedEvents>().persisted.len() == 1
            });

            let path = &app.world().resource::<RecordedEvents>().persisted[0].path;
            let contents = fs::read_to_string(path).unwrap();
            assert!(!contents.contains(normalized_home));
            assert!(contents.contains("~/private/repo/src/lib.rs:9:3"));
        }
    }
}

#[test]
fn purge_removes_all_reports_from_disk_and_pending_state() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 8, CrashConsent::LocalOnly);

    for index in 1..=3 {
        app.world_mut().write_message(WriteCrashReportRequest {
            report: sample_report(&format!("p-{index}"), "boom", 1000 + index as u64),
        });
        wait_until(&mut app, |app| {
            app.world().resource::<RecordedEvents>().persisted.len() == index
        });
    }
    assert_eq!(pending_reports(&mut app).reports.len(), 3);

    app.world_mut().write_message(PurgeCrashReportsRequest);
    wait_until(&mut app, |app| pending_reports(app).reports.is_empty());

    let remaining = fs::read_dir(temp.path()).unwrap().flatten().count();
    assert_eq!(remaining, 0);
}

#[test]
fn consent_gating_only_emits_upload_requests_under_opt_in_upload() {
    let disabled_dir = TempDir::new().unwrap();
    let mut disabled_app = test_app(disabled_dir.path(), 8, CrashConsent::Disabled);
    disabled_app
        .world_mut()
        .write_message(WriteCrashReportRequest {
            report: sample_report("disabled-1", "disabled panic", 100),
        });
    for _ in 0..5 {
        disabled_app.update();
    }
    assert!(
        disabled_app
            .world()
            .resource::<RecordedEvents>()
            .persisted
            .is_empty()
    );
    assert!(
        disabled_app
            .world()
            .resource::<RecordedEvents>()
            .uploads
            .is_empty()
    );

    let local_dir = TempDir::new().unwrap();
    let mut local_app = test_app(local_dir.path(), 8, CrashConsent::LocalOnly);
    local_app
        .world_mut()
        .write_message(WriteCrashReportRequest {
            report: sample_report("local-1", "local panic", 200),
        });
    wait_until(&mut local_app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 1
    });
    local_app
        .world_mut()
        .resource_mut::<RecordedEvents>()
        .discovered
        .clear();
    local_app.world_mut().write_message(ScanCrashReportsRequest);
    wait_until(&mut local_app, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
    });
    assert!(
        local_app
            .world()
            .resource::<RecordedEvents>()
            .uploads
            .is_empty()
    );

    let mut disabled_scan_app = test_app(local_dir.path(), 8, CrashConsent::Disabled);
    disabled_scan_app
        .world_mut()
        .write_message(ScanCrashReportsRequest);
    wait_until(&mut disabled_scan_app, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
    });
    assert_eq!(pending_reports(&mut disabled_scan_app).reports.len(), 1);
    assert!(
        disabled_scan_app
            .world()
            .resource::<RecordedEvents>()
            .uploads
            .is_empty()
    );

    let opt_in_dir = TempDir::new().unwrap();
    let mut opt_in_app = test_app(opt_in_dir.path(), 8, CrashConsent::OptInUpload);
    opt_in_app
        .world_mut()
        .write_message(WriteCrashReportRequest {
            report: sample_report("upload-1", "upload panic", 300),
        });
    wait_until(&mut opt_in_app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 1
            && !app.world().resource::<RecordedEvents>().uploads.is_empty()
    });
    assert_eq!(
        opt_in_app.world().resource::<RecordedEvents>().uploads,
        vec![CrashUploadRequested {
            report_id: "upload-1".to_string(),
        }]
    );

    let mut opt_in_recovery = test_app(opt_in_dir.path(), 8, CrashConsent::OptInUpload);
    wait_until(&mut opt_in_recovery, |app| {
        !app.world()
            .resource::<RecordedEvents>()
            .discovered
            .is_empty()
            && !app.world().resource::<RecordedEvents>().uploads.is_empty()
    });
    assert_eq!(
        opt_in_recovery.world().resource::<RecordedEvents>().uploads,
        vec![CrashUploadRequested {
            report_id: "upload-1".to_string(),
        }]
    );
}

#[test]
fn same_second_fallback_report_ids_are_distinct_and_do_not_overwrite() {
    let temp = TempDir::new().unwrap();
    let mut app = test_app(temp.path(), 8, CrashConsent::LocalOnly);

    app.world_mut().write_message(WriteCrashReportRequest {
        report: sample_report("", "first crash in same second", 1_700_000_999),
    });
    wait_until(&mut app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 1
    });

    app.world_mut().write_message(WriteCrashReportRequest {
        report: sample_report("", "second crash in same second", 1_700_000_999),
    });
    wait_until(&mut app, |app| {
        app.world().resource::<RecordedEvents>().persisted.len() == 2
    });

    let persisted = app.world().resource::<RecordedEvents>().persisted.clone();
    assert_eq!(persisted.len(), 2);
    assert_ne!(persisted[0].report_id, persisted[1].report_id);
    assert_ne!(persisted[0].path, persisted[1].path);
    assert!(persisted[0].path.is_file());
    assert!(persisted[1].path.is_file());

    let first: CrashReport =
        serde_json::from_str(&fs::read_to_string(&persisted[0].path).unwrap()).unwrap();
    let second: CrashReport =
        serde_json::from_str(&fs::read_to_string(&persisted[1].path).unwrap()).unwrap();
    assert_eq!(first.message, "first crash in same second");
    assert_eq!(second.message, "second crash in same second");
    assert_eq!(first.report_id, persisted[0].report_id);
    assert_eq!(second.report_id, persisted[1].report_id);

    let pending = pending_reports(&mut app);
    assert_eq!(pending.reports.len(), 2);
}
