use std::collections::BTreeSet;
use std::ffi::CString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use sha2::{Digest, Sha256};
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;

use super::state::{Sent, Target};
use super::tests::Fixture;
use super::{Publish, Run};

fn publish_development_fixture() -> (Fixture, Vec<(String, PathBuf)>) {
    let mut fixture = Fixture::new();
    let debug = fixture.target.join("debug");
    let desktop_script = b"#!/bin/sh\nprintf opened > \"$TEST_ROOT/opened\"\n";
    fixture.executable(&debug.join("vmux"), b"vmux");
    fixture.executable(&debug.join("vmux_vm"), b"vmux_vm");
    fixture.executable(&debug.join("vmux_service"), b"vmux_service");
    fixture.executable(&debug.join("vmux_desktop"), desktop_script);
    if cfg!(target_os = "macos") {
        fixture.executable(
            &debug.join("Vmux Dev.app/Contents/MacOS/vmux_desktop"),
            desktop_script,
        );
        fixture.executable(
            &debug.join("Vmux Dev.app/Contents/MacOS/vmux_vm"),
            b"vmux_vm",
        );
    }
    assert_eq!(fixture.run(Publish), 0);
    let stamp = fs::read_to_string(debug.join(".vmux-dev-ready")).unwrap();
    let mut lines = stamp.lines();
    assert_eq!(lines.next(), fixture.root.to_str());
    let rows = lines
        .filter(|line| !line.starts_with("head="))
        .map(|line| {
            let (hash, path) = line.split_once("  ").unwrap();
            (hash.to_owned(), PathBuf::from(path))
        })
        .collect::<Vec<_>>();
    (fixture, rows)
}

fn write_stamp(root: &Path, debug: &Path, rows: &[(String, String)]) {
    let mut text = format!("{}\n", root.display());
    for (hash, path) in rows {
        text.push_str(&format!("{hash}  {path}\n"));
    }
    fs::write(debug.join(".vmux-dev-ready"), text).unwrap();
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[test]
fn valid_published_readiness_launches_development_build() {
    let (mut fixture, rows) = publish_development_fixture();
    let debug = fixture.target.join("debug");
    let mut expected = BTreeSet::from([
        debug.join("vmux"),
        debug.join("vmux_vm"),
        debug.join("vmux_service"),
        debug.join("vmux_desktop"),
    ]);
    if cfg!(target_os = "macos") {
        expected.insert(debug.join("Vmux Dev.app/Contents/MacOS/vmux_desktop"));
        expected.insert(debug.join("Vmux Dev.app/Contents/MacOS/vmux_vm"));
    }
    let observed: BTreeSet<PathBuf> = rows.iter().map(|(_, path)| path.clone()).collect();
    assert_eq!(observed, expected);
    assert_eq!(rows.len(), expected.len());
    assert_eq!(
        fixture.run(Run {
            profile: "dev".into(),
            platform: "desktop".into(),
            allow_build: false,
        }),
        0
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("opened")).unwrap(),
        "opened"
    );
}

#[test]
fn duplicate_rows_cannot_hide_a_modified_desktop_executable() {
    for mode in ["single_duplicate", "all_cli_duplicates"] {
        for allow_build in [false, true] {
            let (mut fixture, rows) = publish_development_fixture();
            let debug = fixture.target.join("debug");
            fixture.executable(
                &debug.join("vmux_desktop"),
                b"#!/bin/sh\nprintf tampered > \"$TEST_ROOT/opened\"\n",
            );
            let cli_row = (rows[0].0.clone(), rows[0].1.to_str().unwrap().to_owned());
            let tampered = if mode == "all_cli_duplicates" {
                vec![cli_row; rows.len()]
            } else {
                rows.iter()
                    .map(|(hash, path)| {
                        if path == &debug.join("vmux_desktop") {
                            cli_row.clone()
                        } else {
                            (hash.clone(), path.to_str().unwrap().to_owned())
                        }
                    })
                    .collect()
            };
            write_stamp(&fixture.root, &debug, &tampered);
            assert_ne!(
                fixture.run(Run {
                    profile: "dev".into(),
                    platform: "desktop".into(),
                    allow_build,
                }),
                0,
                "{mode} (allow_build={allow_build}) must refuse launch"
            );
            assert!(!fixture.root.join("opened").exists());
        }
    }
}

#[test]
fn substituted_outside_traversal_missing_and_extra_paths_are_refused() {
    for case in [
        "substituted",
        "outside",
        "traversal_outside",
        "traversal_inside",
        "curdir",
        "missing",
        "extra",
    ] {
        let (mut fixture, rows) = publish_development_fixture();
        let debug = fixture.target.join("debug");
        let extra_path = debug.join("vmux_extra");
        fixture.executable(&extra_path, b"extra");
        let outside_path = fixture.root.join("outside_bin");
        fixture.executable(&outside_path, b"outside");
        let desktop_bytes = fs::read(debug.join("vmux_desktop")).unwrap();
        let mut tampered: Vec<(String, String)> = rows
            .iter()
            .map(|(hash, path)| (hash.clone(), path.to_str().unwrap().to_owned()))
            .collect();
        let desktop_index = rows
            .iter()
            .position(|(_, path)| path == &debug.join("vmux_desktop"))
            .unwrap();
        match case {
            "substituted" => {
                tampered[desktop_index] =
                    (digest(b"extra"), extra_path.to_str().unwrap().to_owned());
            }
            "outside" => {
                tampered[desktop_index] = (
                    digest(b"outside"),
                    outside_path.to_str().unwrap().to_owned(),
                );
            }
            "traversal_outside" => {
                tampered[desktop_index] = (
                    digest(b"outside"),
                    format!("{}/../../outside_bin", debug.display()),
                );
            }
            "traversal_inside" => {
                tampered[desktop_index] = (
                    digest(&desktop_bytes),
                    format!("{}/../debug/vmux_desktop", debug.display()),
                );
            }
            "curdir" => {
                tampered[desktop_index] = (
                    digest(&desktop_bytes),
                    format!("{}/./vmux_desktop", debug.display()),
                );
            }
            "missing" => {
                tampered.pop();
            }
            "extra" => {
                tampered.push((digest(b"extra"), extra_path.to_str().unwrap().to_owned()));
            }
            _ => unreachable!(),
        }
        write_stamp(&fixture.root, &debug, &tampered);
        assert_ne!(
            fixture.run(Run {
                profile: "dev".into(),
                platform: "desktop".into(),
                allow_build: false,
            }),
            0,
            "{case} must refuse launch"
        );
        assert!(!fixture.root.join("opened").exists(), "{case}");
    }
}

#[test]
fn nonregular_stamp_executable_and_directory_inputs_are_refused() {
    let mut cases = vec![
        "stamp_symlink",
        "stamp_fifo",
        "stamp_dir",
        "executable_symlink",
        "executable_fifo",
        "executable_non_executable",
    ];
    if cfg!(target_os = "macos") {
        cases.push("bundle_symlink");
    }
    for case in cases {
        let (mut fixture, _) = publish_development_fixture();
        let debug = fixture.target.join("debug");
        match case {
            "stamp_symlink" => {
                let outside = fixture.root.join("outside-stamp");
                fs::rename(debug.join(".vmux-dev-ready"), &outside).unwrap();
                symlink(&outside, debug.join(".vmux-dev-ready")).unwrap();
            }
            "stamp_fifo" => {
                let stamp = debug.join(".vmux-dev-ready");
                fs::remove_file(&stamp).unwrap();
                let name = CString::new(stamp.as_os_str().as_encoded_bytes()).unwrap();
                assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            }
            "stamp_dir" => {
                let stamp = debug.join(".vmux-dev-ready");
                fs::remove_file(&stamp).unwrap();
                fs::create_dir(&stamp).unwrap();
            }
            "executable_symlink" => {
                let desktop = debug.join("vmux_desktop");
                let outside = fixture.root.join("real-desktop");
                fs::rename(&desktop, &outside).unwrap();
                symlink(&outside, &desktop).unwrap();
            }
            "executable_fifo" => {
                let desktop = debug.join("vmux_desktop");
                fs::remove_file(&desktop).unwrap();
                let name = CString::new(desktop.as_os_str().as_encoded_bytes()).unwrap();
                assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o755) }, 0);
            }
            "executable_non_executable" => {
                let desktop = debug.join("vmux_desktop");
                fs::set_permissions(&desktop, fs::Permissions::from_mode(0o644)).unwrap();
            }
            "bundle_symlink" => {
                let bundle = debug.join("Vmux Dev.app");
                let outside = fixture.root.join("Moved Dev.app");
                fs::rename(&bundle, &outside).unwrap();
                symlink(&outside, &bundle).unwrap();
            }
            _ => unreachable!(),
        }
        let started = Instant::now();
        assert_ne!(
            fixture.run(Run {
                profile: "dev".into(),
                platform: "desktop".into(),
                allow_build: false,
            }),
            0,
            "{case} must refuse launch"
        );
        assert!(started.elapsed() < Duration::from_secs(3), "{case}");
        assert!(!fixture.root.join("opened").exists(), "{case}");
    }
}

#[test]
fn ownership_and_attempt_changes_refuse_launch_admission() {
    for mutation in [
        "attempt_changed",
        "attempt_removed",
        "reparented",
        "detached",
        "root_canceled",
    ] {
        let (mut fixture, _) = publish_development_fixture();
        let operation = fixture.operation;
        let other = fixture.app.world_mut().spawn(OperationState::Running).id();
        fixture
            .app
            .add_observer(
                move |added: On<Add<Target>>, mut commands: Commands| match mutation {
                    "attempt_changed" => {
                        commands.entity(added.entity).insert(crate::Attempt(2));
                    }
                    "attempt_removed" => {
                        commands.entity(added.entity).remove::<crate::Attempt>();
                    }
                    "reparented" => {
                        commands.entity(added.entity).insert(ChildOf(other));
                    }
                    "detached" => {
                        commands.entity(added.entity).remove::<ChildOf>();
                    }
                    "root_canceled" => {
                        commands.entity(operation).insert(OperationState::Canceled);
                    }
                    _ => unreachable!(),
                },
            );
        fixture
            .app
            .world_mut()
            .entity_mut(operation)
            .remove::<CliOutcome>()
            .insert(OperationState::Running);
        let step = fixture
            .app
            .world_mut()
            .spawn((
                crate::Step,
                Run {
                    profile: "dev".into(),
                    platform: "desktop".into(),
                    allow_build: false,
                },
                crate::Attempt(1),
                OperationState::Pending,
                ChildOf(operation),
            ))
            .id();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            fixture.app.update();
            let settled = fixture.app.world().get::<CliOutcome>(operation).is_some()
                || (mutation == "root_canceled" && fixture.app.world().get::<Sent>(step).is_some());
            if settled {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{mutation}: operation did not settle"
            );
            thread::park_timeout(Duration::from_millis(10));
        }
        assert!(
            !fixture.root.join("opened").exists(),
            "{mutation} admitted launch"
        );
        if mutation != "root_canceled" {
            let result = fixture.app.world().get::<CliOutcome>(operation).unwrap();
            assert!(result.0.is_err(), "{mutation} unexpectedly succeeded");
        }
    }
}
