use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::Path;
use std::process::{self, Command};
use std::str;
use std::thread;
use std::time::{Duration, Instant};

use super::Fixture;
use crate::environment::EnvVar;
use crate::target_lock::TryTargetLock;
use crate::*;

#[test]
fn typed_cargo_preserves_arguments_environment_overrides_and_probe_fallbacks() {
    for probe in [
        None,
        Some("exit 7"),
        Some("[ \"$1\" = '--version' ]"),
        Some("printf '\\377'; exit 0"),
    ] {
        let mut fixture = Fixture::new();
        let step = fixture.cargo(&["fmt", "--", "space in argument"]);
        if let Some(probe) = probe {
            fixture.program("sccache", probe);
        }
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings
            .0
            .values
            .insert(("VMUX_DISABLE_SCCACHE").into(), ("0").into());
        settings.0.values.insert(("CI").into(), ("false").into());
        settings
            .0
            .values
            .insert(("CARGO_INCREMENTAL").into(), ("custom").into());
        settings
            .0
            .values
            .insert(("CMAKE_C_COMPILER_LAUNCHER").into(), ("custom-c").into());
        settings
            .0
            .values
            .insert(("TAILWINDCSS_BIN").into(), ("selected-tailwind").into());
        assert_eq!(fixture.result(), 0);
        assert_eq!(
            fs::read_to_string(fixture.directory.path().join("arguments")).unwrap(),
            "fmt\n--\nspace in argument\n"
        );
        let environment = fs::read_to_string(fixture.directory.path().join("environment")).unwrap();
        let values: Vec<_> = environment.split('|').collect();
        assert_eq!(values[0], "custom");
        assert!(values[1].ends_with("/cef-sdk"));
        assert_eq!(values[2], "custom-c");
        assert_eq!(
            values[3],
            if probe == Some("printf '\\377'; exit 0") {
                "sccache"
            } else {
                ""
            }
        );
        assert_eq!(
            values[4],
            if probe == Some("printf '\\377'; exit 0") {
                "sccache"
            } else {
                ""
            }
        );
        assert_eq!(values[5], "selected-tailwind");
        assert_eq!(
            Path::new(values[6]),
            fixture
                .directory
                .path()
                .canonicalize()
                .unwrap()
                .join("target")
        );
        assert_eq!(
            Path::new(values[7]),
            fixture.directory.path().canonicalize().unwrap()
        );
        assert_eq!(values[8], process::id().to_string());
        assert_eq!(Path::new(values[9]), env::current_exe().unwrap());
        assert_eq!(
            EnvVar::from((
                &fixture.app.world().get::<Settings>(step).unwrap().0,
                "CARGO_INCREMENTAL"
            ))
            .0,
            Some(OsStr::new("custom"))
        );
    }
}

#[test]
fn typed_cargo_records_the_existing_git_seed_contract_and_replaces_old_markers() {
    for original in [None, Some(""), Some("0")] {
        let mut fixture = Fixture::new();
        let step = fixture.cargo(&["build", "--package", "fixture"]);
        let root = fixture.directory.path().canonicalize().unwrap();
        fs::create_dir_all(root.join(".cargo")).unwrap();
        fs::create_dir_all(root.join("nested")).unwrap();
        fs::create_dir_all(root.join("target/.vmux-seed")).unwrap();
        fs::write(root.join("target/.vmux-seed/obsolete"), "").unwrap();
        let files = [
            ".cargo/config.toml",
            "Cargo.lock",
            "Cargo.toml",
            "nested/Cargo.toml",
        ];
        for file in files {
            fs::write(root.join(file), format!("fixture: {file}\n")).unwrap();
        }
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings.0.values.insert(("CI").into(), ("false").into());
        settings
            .0
            .values
            .insert(("RUSTFLAGS").into(), ("-C debuginfo=0").into());
        if let Some(original) = original {
            settings
                .0
                .values
                .insert(("CARGO_INCREMENTAL").into(), (original).into());
        }
        let incremental = if original == Some("0") { "0" } else { "1" };
        let mut input = format!(
            "cargo=cargo fixture 1\nrustc=rustc fixture 1\nhost: fixture-host\nrustc-wrapper=\nrustc-workspace-wrapper=\ncargo-incremental={incremental}\nrustflags=-C debuginfo=0\ncargo-encoded-rustflags=\ncargo-build-target=\nmacosx-deployment-target=\n"
        );
        for file in files {
            input.push_str(&format!("file={file}\n"));
        }
        let output = Command::new("/usr/bin/git")
            .current_dir(&root)
            .arg("hash-object")
            .args(files)
            .output()
            .unwrap();
        assert!(output.status.success());
        input.push_str(str::from_utf8(&output.stdout).unwrap());
        fs::write(root.join("seed-input"), input).unwrap();
        let output = Command::new("/usr/bin/git")
            .current_dir(&root)
            .args(["hash-object", "seed-input"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let expected = String::from_utf8(output.stdout).unwrap();
        assert_eq!(fixture.result(), 0);
        let markers: Vec<_> = fs::read_dir(root.join("target/.vmux-seed"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(markers, vec![OsString::from(expected.trim())]);
        assert_eq!(
            EnvVar::from((
                &fixture.app.world().get::<Settings>(step).unwrap().0,
                "CARGO_INCREMENTAL"
            ))
            .0,
            original.map(OsStr::new)
        );
        assert_eq!(
            EnvVar::from((
                &fixture
                    .app
                    .world()
                    .get::<Settings>(fixture.operation)
                    .unwrap()
                    .0,
                "CARGO_INCREMENTAL"
            ))
            .0,
            original.map(OsStr::new)
        );
    }
}

#[test]
fn typed_cargo_failure_preserves_exit_code_and_skips_seed_publication() {
    let mut fixture = Fixture::new();
    let step = fixture.cargo(&["build"]);
    let mut settings = fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap();
    settings.0.values.insert(("CI").into(), ("false").into());
    settings
        .0
        .values
        .insert(("VMUX_CARGO_FIXTURE_EXIT").into(), ("37").into());
    assert_eq!(fixture.result(), 37);
    assert!(!fixture.directory.path().join("target/.vmux-seed").exists());
    assert_eq!(
        EnvVar::from((
            &fixture.app.world().get::<Settings>(step).unwrap().0,
            "CARGO_INCREMENTAL"
        ))
        .0,
        None
    );
}

#[test]
fn typed_cargo_seed_failure_preserves_the_marker_and_reports_failure_after_the_tool_succeeds() {
    let mut fixture = Fixture::new();
    fixture.cargo(&["build"]);
    fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap()
        .0
        .values
        .insert(("CI").into(), ("false").into());
    let target = fixture.directory.path().join("target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join(".vmux-seed"), "protected marker").unwrap();
    assert_eq!(fixture.result(), 1);
    assert_eq!(
        fs::read_to_string(fixture.directory.path().join("arguments")).unwrap(),
        "build\n"
    );
    assert_eq!(
        fs::read_to_string(target.join(".vmux-seed")).unwrap(),
        "protected marker"
    );
}

#[test]
fn typed_cargo_in_ci_clears_inherited_cef_and_preserves_the_selected_wrapper() {
    let mut fixture = Fixture::new();
    fixture.cargo(&["build"]);
    fixture.program("sccache", "exit 0");
    let mut settings = fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap();
    settings
        .0
        .values
        .insert(("VMUX_DISABLE_SCCACHE").into(), ("0").into());
    settings.0.values.remove(OsStr::new("VMUX_CEF_SDK_CACHE"));
    settings
        .0
        .values
        .insert(("CEF_PATH").into(), ("inherited-sdk").into());
    settings
        .0
        .values
        .insert(("RUSTC_WRAPPER").into(), ("selected-wrapper").into());
    assert_eq!(fixture.result(), 0);
    let environment = fs::read_to_string(fixture.directory.path().join("environment")).unwrap();
    let values: Vec<_> = environment.split('|').collect();
    assert_eq!(values[0], "0");
    assert_eq!(values[1], "");
    assert_eq!(values[2], "sccache");
    assert_eq!(values[3], "sccache");
    assert_eq!(values[4], "selected-wrapper");
    assert!(!fixture.directory.path().join("target/.vmux-seed").exists());
}

#[test]
fn canceled_cargo_probe_drains_its_process_and_retains_the_target_until_completion() {
    let mut fixture = Fixture::new();
    let step = fixture.cargo(&["build"]);
    fixture.program(
        "sccache",
        "printf '%s' \"$$\" > \"$VMUX_CARGO_FIXTURE/probe-pid.pending\" && mv \"$VMUX_CARGO_FIXTURE/probe-pid.pending\" \"$VMUX_CARGO_FIXTURE/probe-pid\"; exec /bin/sleep 30",
    );
    fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap()
        .0
        .values
        .insert(("VMUX_DISABLE_SCCACHE").into(), ("0").into());
    let checkout = fixture
        .app
        .world()
        .get::<Checkout>(fixture.operation)
        .unwrap()
        .clone();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.operation)
        .insert(Lease(Arc::new(
            TargetLock::try_from((&checkout.root, &checkout.target)).unwrap(),
        )));
    let deadline = Instant::now() + Duration::from_secs(5);
    let pid = loop {
        fixture.app.update();
        if let Ok(text) = fs::read_to_string(fixture.directory.path().join("probe-pid"))
            && let Ok(pid) = text.parse::<u32>()
        {
            break pid;
        }
        assert!(Instant::now() < deadline, "Cargo probe did not start");
        thread::park_timeout(Duration::from_millis(5));
    };
    assert!(crate::platform::SignalAlive::from(pid).0);
    assert!(
        TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
            .unwrap()
            .0
            .is_none()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.operation)
        .insert(OperationState::Canceled);
    loop {
        fixture.app.update();
        if fixture.app.world().get::<Completed>(step).is_some() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Canceled Cargo probe did not drain"
        );
        thread::park_timeout(Duration::from_millis(5));
    }
    assert!(!crate::platform::SignalAlive::from(pid).0);
    assert!(!fixture.directory.path().join("arguments").exists());
    assert!(!fixture.directory.path().join("target/.vmux-seed").exists());
    assert_eq!(
        EnvVar::from((
            &fixture.app.world().get::<Settings>(step).unwrap().0,
            "CARGO_INCREMENTAL"
        ))
        .0,
        None
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.operation)
        .remove::<Lease>();
    assert!(
        TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
            .unwrap()
            .0
            .is_some()
    );
}

#[test]
fn failed_predecessor_preserves_its_exit_code_and_refuses_later_side_effects() {
    let mut fixture = Fixture::new();
    fixture.step("exit 37");
    fixture.step("printf unexpected > later");
    assert_eq!(fixture.result(), 37);
    assert!(!fixture.directory.path().join("later").exists());
}

#[test]
fn successful_steps_follow_their_dependencies_before_reporting_completion() {
    let mut fixture = Fixture::new();
    fixture.step("printf first > order");
    fixture.step("test \"$(cat order)\" = first && printf second >> order");
    assert_eq!(fixture.result(), 0);
    assert_eq!(
        fs::read_to_string(fixture.directory.path().join("order")).unwrap(),
        "firstsecond"
    );
}

#[test]
fn stale_completion_cannot_advance_the_current_attempt() {
    let mut fixture = Fixture::new();
    let step = fixture.step("exit 99");
    fixture
        .app
        .world_mut()
        .entity_mut(step)
        .remove::<debug::Tool>();
    fixture.app.world_mut().entity_mut(step).insert((
        Running,
        Started {
            context: fixture.operation,
            attempt: 1,
        },
        NativeSubmitted,
        debug::Captured {
            root: fixture.operation,
            attempt: 1,
        },
    ));
    fixture.app.world_mut().write_message(Completion {
        entity: step,
        context: fixture.operation,
        attempt: 0,
        result: Ok(()),
    });
    fixture.app.update();
    assert!(fixture.app.world().get::<Completed>(step).is_none());
    assert!(
        fixture
            .app
            .world()
            .get::<CliOutcome>(fixture.operation)
            .is_none()
    );
    fixture.app.world_mut().write_message(Completion {
        entity: step,
        context: fixture.operation,
        attempt: 1,
        result: Ok(()),
    });
    assert_eq!(fixture.result(), 0);
}
