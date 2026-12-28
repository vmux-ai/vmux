use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;

use bevy_app::App;
use bevy_ecs::hierarchy::ChildOf;
use bevy_ecs::query::With;
use vmux_ecs::Order;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

use super::{
    BrowserRuntimeProbe, BrowserRuntimeState, DEFAULT_DISK_FAIL_GIB, DEFAULT_DISK_WARN_GIB,
    DoctorCheck, DoctorCheckDetail, DoctorCheckKind, DoctorCheckStatus, DoctorFormat, DoctorPlugin,
    DoctorProbeSnapshot, DoctorReport, DoctorReportOutput, DoctorSpec,
};
use crate::policy::GIB;

fn healthy_snapshot() -> DoctorProbeSnapshot {
    DoctorProbeSnapshot {
        rustc_version: Some("rustc 1.90.0 (abc123 2026-01-01)".to_owned()),
        cargo_version: Some("cargo 1.90.0 (def456 2026-01-01)".to_owned()),
        nightly_toolchain: Some("nightly-2026-08-20-aarch64-apple-darwin".to_owned()),
        cargo_dylint_version: Some("cargo-dylint 4.1.0".to_owned()),
        browser_runtime: BrowserRuntimeProbe {
            platform: "macos".to_owned(),
            kind: "cef".to_owned(),
            state: BrowserRuntimeState::Ready,
            detail: "CEF SDK cache found".to_owned(),
            remediation: None,
        },
        git_repo_detected: true,
        git_pre_push_hook: true,
        disk_available_bytes: Some(80 * GIB),
    }
}

fn run_doctor_with_snapshot(
    arguments: BTreeMap<String, Vec<OsString>>,
    snapshot: DoctorProbeSnapshot,
) -> (
    Result<u8, String>,
    DoctorReport,
    String,
    Vec<(DoctorCheckKind, DoctorCheckStatus, String)>,
) {
    let mut app = App::new();
    app.add_plugins(DoctorPlugin);
    let entity = app
        .world_mut()
        .spawn((
            CliInvocation {
                command: "dx.doctor".into(),
                arguments,
            },
            snapshot,
        ))
        .id();
    app.update();

    let outcome = app
        .world()
        .get::<CliOutcome>(entity)
        .expect("CliOutcome populated")
        .0
        .clone();
    let report = app
        .world()
        .get::<DoctorReport>(entity)
        .expect("DoctorReport populated")
        .clone();
    let output = app
        .world()
        .get::<DoctorReportOutput>(entity)
        .expect("DoctorReportOutput populated")
        .0
        .clone();
    let mut query = app.world_mut().query_filtered::<(
        &ChildOf,
        &Order,
        &DoctorCheckKind,
        &DoctorCheckStatus,
        &DoctorCheckDetail,
    ), With<DoctorCheck>>();
    let mut checks: Vec<_> = query
        .iter(app.world())
        .filter(|(parent, _, _, _, _)| parent.parent() == entity)
        .map(|(_, order, kind, status, detail)| (order.0, *kind, *status, detail.summary.clone()))
        .collect();
    checks.sort_by_key(|(order, _, _, _)| *order);
    let ordered = checks
        .into_iter()
        .map(|(_, kind, status, summary)| (kind, status, summary))
        .collect();
    (outcome, report, output, ordered)
}

#[test]
fn healthy_snapshot_spawns_five_passing_checks_and_exits_zero() {
    let (outcome, report, output, checks) =
        run_doctor_with_snapshot(BTreeMap::new(), healthy_snapshot());

    assert_eq!(outcome, Ok(0));
    assert!(report.ok);
    assert_eq!(report.pass_count, 5);
    assert_eq!(report.warn_count, 0);
    assert_eq!(report.fail_count, 0);
    assert_eq!(checks.len(), 5);
    assert_eq!(
        checks
            .iter()
            .map(|(kind, status, _)| (*kind, *status))
            .collect::<Vec<_>>(),
        vec![
            (DoctorCheckKind::RustToolchain, DoctorCheckStatus::Pass),
            (DoctorCheckKind::NightlyDylint, DoctorCheckStatus::Pass),
            (DoctorCheckKind::BrowserRuntime, DoctorCheckStatus::Pass),
            (DoctorCheckKind::GitHooks, DoctorCheckStatus::Pass),
            (DoctorCheckKind::DiskHeadroom, DoctorCheckStatus::Pass),
        ]
    );
    assert!(output.contains("vmux doctor: environment healthy"));
    assert!(output.contains("[PASS] rust_toolchain:"));
    assert!(output.contains("Summary: 5 passed, 0 warnings, 0 failed"));
}

#[test]
fn json_flag_serializes_structured_report_and_warnings_keep_zero_exit() {
    let mut snapshot = healthy_snapshot();
    snapshot.nightly_toolchain = None;
    snapshot.git_pre_push_hook = false;
    snapshot.browser_runtime.state = BrowserRuntimeState::FallbackOnly;
    snapshot.browser_runtime.remediation = Some("Run `vmux setup`".to_owned());
    snapshot.disk_available_bytes = Some(12 * GIB);

    let (outcome, report, output, _) = run_doctor_with_snapshot(
        BTreeMap::from([("json".into(), vec!["true".into()])]),
        snapshot,
    );

    assert_eq!(outcome, Ok(0));
    assert!(report.ok);
    assert_eq!(report.pass_count, 1);
    assert_eq!(report.warn_count, 4);
    assert_eq!(report.fail_count, 0);

    let parsed: DoctorReport = serde_json::from_str(&output).expect("valid JSON report");
    assert_eq!(parsed, report);
}

#[test]
fn failing_checks_return_nonzero_exit_and_include_remediation() {
    let mut snapshot = healthy_snapshot();
    snapshot.rustc_version = None;
    snapshot.browser_runtime = BrowserRuntimeProbe {
        platform: "linux".to_owned(),
        kind: "webkit2gtk".to_owned(),
        state: BrowserRuntimeState::Unavailable,
        detail: "Missing webkit2gtk".to_owned(),
        remediation: Some("Install libwebkit2gtk-4.1-dev".to_owned()),
    };
    snapshot.disk_available_bytes = Some(2 * GIB);

    let (outcome, report, output, _) = run_doctor_with_snapshot(BTreeMap::new(), snapshot);

    assert_eq!(outcome, Ok(1));
    assert!(!report.ok);
    assert_eq!(report.fail_count, 3);
    assert!(output.contains("vmux doctor: environment issues detected"));
    assert!(output.contains("[FAIL] rust_toolchain:"));
    assert!(output.contains("[FAIL] browser_runtime:"));
    assert!(output.contains("[FAIL] disk_headroom:"));
    assert!(output.contains("fix: Install Rust via https://rustup.rs"));
    assert!(output.contains("fix: Install libwebkit2gtk-4.1-dev"));
}

#[test]
fn direct_doctor_spec_runs_without_cli_invocation() {
    let mut app = App::new();
    app.add_plugins(DoctorPlugin);
    let entity = app
        .world_mut()
        .spawn((
            DoctorSpec {
                root: PathBuf::from("."),
                format: DoctorFormat::Json,
                disk_warn_gib: DEFAULT_DISK_WARN_GIB,
                disk_fail_gib: DEFAULT_DISK_FAIL_GIB,
            },
            healthy_snapshot(),
        ))
        .id();
    app.update();

    assert_eq!(
        app.world().get::<CliOutcome>(entity).map(|item| &item.0),
        Some(&Ok(0))
    );
    let report = app
        .world()
        .get::<DoctorReport>(entity)
        .expect("DoctorReport emitted");
    assert_eq!(report.pass_count, 5);
}
