#![cfg(feature = "development")]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use bevy_app::App;
use vmux_dx::DxPlugin;
use vmux_dx::doctor::{
    BrowserRuntimeProbe, BrowserRuntimeState, DoctorCheckKind, DoctorCheckStatus,
    DoctorProbeSnapshot, DoctorReport, DoctorReportOutput,
};
use vmux_dx::policy::GIB;
use vmux_dx::scaffold::{
    AppProfile, AppScaffoldError, AppScaffoldFailure, AppScaffoldOutcome, AppScaffoldSpec,
    PlannedAppFiles, ScaffoldPlugin, ScaffoldResult,
};
use vmux_ecs::cli::{CliInvocation, CliOutcome};

#[test]
fn dx_plugin_handles_doctor_cli_json_and_failure_exit_codes() {
    let mut app = App::new();
    app.add_plugins(DxPlugin);

    let pass_entity = app
        .world_mut()
        .spawn((
            CliInvocation {
                command: "dx.doctor".into(),
                arguments: BTreeMap::from([("json".into(), vec![OsString::from("true")])]),
            },
            DoctorProbeSnapshot {
                rustc_version: Some("rustc 1.90.0".into()),
                cargo_version: Some("cargo 1.90.0".into()),
                nightly_toolchain: Some("nightly-2026-08-20".into()),
                cargo_dylint_version: Some("cargo-dylint 4.1.0".into()),
                browser_runtime: BrowserRuntimeProbe {
                    platform: "macos".into(),
                    kind: "cef".into(),
                    state: BrowserRuntimeState::Ready,
                    detail: "CEF ready".into(),
                    remediation: None,
                },
                git_repo_detected: true,
                git_pre_push_hook: true,
                disk_available_bytes: Some(64 * GIB),
            },
        ))
        .id();

    let fail_entity = app
        .world_mut()
        .spawn((
            CliInvocation {
                command: "dx.doctor".into(),
                arguments: BTreeMap::new(),
            },
            DoctorProbeSnapshot {
                rustc_version: None,
                cargo_version: None,
                nightly_toolchain: None,
                cargo_dylint_version: None,
                browser_runtime: BrowserRuntimeProbe {
                    platform: "linux".into(),
                    kind: "webkit2gtk".into(),
                    state: BrowserRuntimeState::Unavailable,
                    detail: "No browser runtime".into(),
                    remediation: Some("Install libwebkit2gtk-4.1-dev".into()),
                },
                git_repo_detected: false,
                git_pre_push_hook: false,
                disk_available_bytes: Some(GIB),
            },
        ))
        .id();

    app.update();

    assert_eq!(
        app.world()
            .get::<CliOutcome>(pass_entity)
            .map(|item| &item.0),
        Some(&Ok(0))
    );
    let json_text = &app
        .world()
        .get::<DoctorReportOutput>(pass_entity)
        .expect("json output")
        .0;
    let parsed: DoctorReport = serde_json::from_str(json_text).expect("valid doctor JSON");
    assert!(parsed.ok);
    assert_eq!(parsed.pass_count, 5);
    assert_eq!(parsed.checks.len(), 5);
    assert_eq!(parsed.checks[0].kind, DoctorCheckKind::RustToolchain);
    assert_eq!(parsed.checks[0].status, DoctorCheckStatus::Pass);

    assert_eq!(
        app.world()
            .get::<CliOutcome>(fail_entity)
            .map(|item| &item.0),
        Some(&Ok(1))
    );
    let fail_report = app
        .world()
        .get::<DoctorReport>(fail_entity)
        .expect("fail report");
    assert!(!fail_report.ok);
    assert_eq!(fail_report.fail_count, 3);
    assert_eq!(fail_report.warn_count, 2);
}

#[test]
fn app_scaffold_spec_generates_all_four_profiles_with_valid_comment_free_rust() {
    let dir = tempfile::tempdir().expect("tempdir");
    let cases = [
        (
            AppProfile::Desktop,
            "features = [\"desktop\"]",
            "DesktopPlugin::titled",
        ),
        (
            AppProfile::Web,
            "features = [\"web\"]",
            "WebPlugin::bind(addr)",
        ),
        (AppProfile::Tui, "features = [\"tui\"]", "TUI ready"),
        (
            AppProfile::Headless,
            "features = [\"ecs\"]",
            "MinimalPlugins",
        ),
    ];

    for (profile, expected_feature, expected_main_token) in cases {
        let label: &'static str = profile.into();
        let name = format!("starter_{label}");
        let target_dir = dir.path().join(&name);
        let spec = AppScaffoldSpec {
            name: name.clone(),
            target_dir: target_dir.clone(),
            profile,
            sdk_version: "0.0.35".to_owned(),
            force: false,
        };

        let planned = PlannedAppFiles::try_from(&spec).expect("valid scaffold plan");
        assert_eq!(planned.0.len(), 4);

        let result = ScaffoldResult::try_from(&spec).expect("atomic scaffold write");
        assert_eq!(result.name, name);
        assert_eq!(result.profile, profile);
        assert_eq!(
            result.files,
            vec![
                PathBuf::from("Cargo.toml"),
                PathBuf::from("src/main.rs"),
                PathBuf::from("README.md"),
                PathBuf::from(".gitignore"),
            ]
        );

        let cargo = fs::read_to_string(target_dir.join("Cargo.toml")).expect("Cargo.toml");
        assert!(cargo.contains(&format!("name = \"{name}\"")), "{cargo}");
        assert!(cargo.contains(expected_feature), "{cargo}");
        assert!(cargo.contains("bevy_app = \"0.20\""), "{cargo}");
        assert!(cargo.contains("bevy_ecs = \"0.20\""), "{cargo}");

        let main_rs = fs::read_to_string(target_dir.join("src/main.rs")).expect("src/main.rs");
        assert!(main_rs.contains(expected_main_token), "{main_rs}");
        let mut in_string = false;
        let bytes = main_rs.as_bytes();
        let mut idx = 0;
        while idx < bytes.len() {
            if in_string {
                if bytes[idx] == b'\\' {
                    idx += 2;
                    continue;
                }
                if bytes[idx] == b'"' {
                    in_string = false;
                }
            } else if bytes[idx] == b'"' {
                in_string = true;
            } else if idx + 1 < bytes.len()
                && bytes[idx] == b'/'
                && (bytes[idx + 1] == b'/' || bytes[idx + 1] == b'*')
            {
                panic!("generated {label} src/main.rs must contain zero Rust comments");
            }
            idx += 1;
        }
        assert!(!main_rs.contains(".unwrap()"), "zero unwrap in {label}");
        assert!(
            syn::parse_file(&main_rs).is_ok(),
            "generated {label} src/main.rs must parse as valid Rust"
        );

        let readme = fs::read_to_string(target_dir.join("README.md")).expect("README.md");
        assert!(readme.contains(&format!("# {name}")));
        let gitignore = fs::read_to_string(target_dir.join(".gitignore")).expect(".gitignore");
        assert!(gitignore.contains("/target"));
    }
}

#[test]
fn app_scaffold_spec_rejects_invalid_names_and_non_empty_dirs_unless_forced() {
    let dir = tempfile::tempdir().expect("tempdir");

    for bad in [
        "",
        "123app",
        "BadName",
        "bad-hyphen",
        "bad space",
        "bad/slash",
    ] {
        let spec = AppScaffoldSpec {
            name: bad.to_owned(),
            target_dir: dir.path().join("out"),
            profile: AppProfile::Headless,
            sdk_version: "0.0.35".to_owned(),
            force: false,
        };
        assert_eq!(
            PlannedAppFiles::try_from(&spec),
            Err(AppScaffoldError::InvalidName(bad.to_owned()))
        );
    }

    for reserved in ["fn", "struct", "match", "crate", "async"] {
        let spec = AppScaffoldSpec {
            name: reserved.to_owned(),
            target_dir: dir.path().join("out"),
            profile: AppProfile::Headless,
            sdk_version: "0.0.35".to_owned(),
            force: false,
        };
        assert_eq!(
            PlannedAppFiles::try_from(&spec),
            Err(AppScaffoldError::ReservedName(reserved.to_owned()))
        );
    }

    let occupied = dir.path().join("occupied_app");
    fs::create_dir_all(&occupied).expect("mkdir");
    fs::write(occupied.join("existing.txt"), "keep\n").expect("write");

    let mut app = App::new();
    app.add_plugins(ScaffoldPlugin);
    let rejected = app
        .world_mut()
        .spawn(AppScaffoldSpec {
            name: "occupied_app".to_owned(),
            target_dir: occupied.clone(),
            profile: AppProfile::Tui,
            sdk_version: "0.0.35".to_owned(),
            force: false,
        })
        .id();
    app.update();
    assert_eq!(
        app.world().get::<AppScaffoldFailure>(rejected),
        Some(&AppScaffoldFailure(AppScaffoldError::TargetNotEmpty(
            occupied.clone()
        )))
    );

    let forced = app
        .world_mut()
        .spawn(AppScaffoldSpec {
            name: "occupied_app".to_owned(),
            target_dir: occupied.clone(),
            profile: AppProfile::Tui,
            sdk_version: "0.0.35".to_owned(),
            force: true,
        })
        .id();
    app.update();
    let outcome = app
        .world()
        .get::<AppScaffoldOutcome>(forced)
        .expect("forced scaffold succeeds");
    assert_eq!(outcome.0.profile, AppProfile::Tui);
    assert!(occupied.join("Cargo.toml").is_file());
    assert!(occupied.join("src/main.rs").is_file());
}
