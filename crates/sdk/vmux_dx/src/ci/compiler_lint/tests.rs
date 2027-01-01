use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::environment::Environment;
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::storage::Storage;
use crate::{Accepted, Attempt, DxPlugin, Settings, target_lock};
use bevy_app::App;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliOutcome;
use vmux_ecs::time::TimePlugin;

use crate::ci::CiWorkflowPlugin;

struct Fixture {
    _directory: tempfile::TempDir,
    app: App,
    root: PathBuf,
    operation: Entity,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let target = root.join("target");
        fs::create_dir_all(target.join("debug")).unwrap();
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        fs::copy(repo_root.join("vmux.toml"), root.join("vmux.toml")).unwrap();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let checkout = Checkout {
            root: root.clone(),
            target: target.clone(),
            build_target: None,
        };
        let mut environment = Environment::default();
        environment
            .values
            .insert(("VMUX_BUILD_STORAGE_MIN_GIB").into(), ("0").into());
        environment
            .values
            .insert(("VMUX_BUILD_STORAGE_WARN_GIB").into(), ("0").into());
        environment.values.insert(
            ("PATH").into(),
            (format!("{}:/usr/bin:/bin", bin.display())).into(),
        );
        environment
            .values
            .insert(("TEST_ROOT").into(), (root.as_os_str()).into());
        let storage = Storage::from(Policy::try_from(&environment).unwrap());
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_manifest::RegistryPlugin,
            DxPlugin,
            CiWorkflowPlugin,
        ));
        let operation = app
            .world_mut()
            .spawn((
                Accepted,
                checkout,
                Settings(environment),
                storage,
                OperationState::Running,
            ))
            .id();
        let mut fixture = Self {
            _directory: directory,
            app,
            root,
            operation,
        };
        fixture.compiler(repo_root);
        fixture
    }

    fn compiler(&mut self, repo_root: &Path) {
        let source = repo_root.join("crates/sdk/vmux_dx/lints");
        let library = self.root.join("crates/sdk/vmux_dx/lints");
        fs::create_dir_all(&library).unwrap();
        for file in ["rust-toolchain.toml", "tool-versions.toml"] {
            fs::copy(source.join(file), library.join(file)).unwrap();
        }
        for tool in ["cargo", "rustup"] {
            let path = self.root.join("bin").join(tool);
            fs::write(
                &path,
                r#"#!/bin/sh
printf '%s|%s|%s|%s|%s|%s\n' "$*" "$PWD" "$CARGO_TARGET_DIR" "$CARGO_BUILD_TARGET" "$RUSTFLAGS" "$DYLINT_DRIVER_PATH" >> "$TEST_ROOT/compiler-events"
if [ "$1" = +nightly-2026-08-20 ] && [ "$2" = install ] && [ "$COMPILER_FAIL_INSTALL" = 1 ]; then exit 23; fi
"#,
            )
            .unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = self.root.join("bin/df");
        fs::write(
            &path,
            r#"#!/bin/sh
if [ ! -f "$TEST_ROOT/compiler-capacity" ]; then
  printf 1 > "$TEST_ROOT/compiler-capacity"
  blocks="${COMPILER_FREE_FIRST:-104857600}"
else
  printf 2 > "$TEST_ROOT/compiler-capacity"
  blocks="${COMPILER_FREE_SECOND:-104857600}"
fi
printf 'Filesystem 1024-blocks Used Available Capacity Mounted\nfixture 209715200 0 %s 0%% /\n' "$blocks"
"#,
        )
        .unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let mut settings = self
            .app
            .world_mut()
            .get_mut::<Settings>(self.operation)
            .unwrap();
        settings
            .0
            .values
            .insert(("CARGO_BIN").into(), (self.root.join("bin/cargo")).into());
        settings
            .0
            .values
            .insert(("RUSTUP_BIN").into(), (self.root.join("bin/rustup")).into());
        settings.0.values.insert(
            ("CARGO_BUILD_TARGET").into(),
            ("wasm32-unknown-unknown").into(),
        );
        settings
            .0
            .values
            .insert(("RUSTFLAGS").into(), ("inherited flags").into());
    }

    fn run(&mut self, work: super::Run) -> u8 {
        self.app
            .world_mut()
            .entity_mut(self.operation)
            .remove::<CliOutcome>()
            .insert(OperationState::Running);
        self.app.world_mut().spawn((
            work,
            Attempt(1),
            OperationState::Pending,
            ChildOf(self.operation),
        ));
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.app.update();
            if let Some(result) = self.app.world().get::<CliOutcome>(self.operation) {
                return result.0.as_ref().copied().unwrap_or(1);
            }
            assert!(
                Instant::now() < deadline,
                "compiler lint operation did not finish"
            );
            thread::park_timeout(Duration::from_millis(10));
        }
    }
}

#[test]
fn compiler_request_sequences_tools_and_clears_product_compiler_context() {
    let mut fixture = Fixture::new();
    assert_eq!(
        fixture.run(super::Run {
            fixtures: true,
            arguments: Some(vec![
                "--locked".into(),
                "--features".into(),
                "headless".into()
            ]),
        }),
        0
    );
    let events = fs::read_to_string(fixture.root.join("compiler-events")).unwrap();
    let lines: Vec<_> = events.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("toolchain install nightly-2026-08-20 "));
    assert!(lines[1].starts_with("+nightly-2026-08-20 install cargo-dylint dylint-link "));
    assert!(lines[2].starts_with("+nightly-2026-08-20 test --locked --lib|"));
    assert!(
        lines[3]
            .split('|')
            .next()
            .unwrap()
            .ends_with("-- --locked --features headless")
    );
    for line in lines {
        let fields: Vec<_> = line.split('|').collect();
        assert_eq!(
            fields[2],
            fixture.root.join(".vmux/lints").to_str().unwrap()
        );
        assert_eq!(fields[3], "");
        assert_eq!(fields[4], "");
        assert_eq!(
            fields[5],
            fixture.root.join(".vmux/dylint-drivers").to_str().unwrap()
        );
    }
}

#[test]
fn compiler_preparation_and_tool_failures_prevent_later_steps() {
    for failure in ["metadata", "cache", "install"] {
        let mut fixture = Fixture::new();
        match failure {
            "metadata" => fs::write(
                fixture
                    .root
                    .join("crates/sdk/vmux_dx/lints/tool-versions.toml"),
                vec![b'x'; 4097],
            )
            .unwrap(),
            "cache" => {
                let outside = fixture.root.join("outside");
                fs::create_dir(&outside).unwrap();
                symlink(&outside, fixture.root.join(".vmux")).unwrap();
            }
            "install" => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<Settings>(fixture.operation)
                    .unwrap()
                    .0
                    .values
                    .insert("COMPILER_FAIL_INSTALL".into(), "1".into());
            }
            _ => unreachable!(),
        }
        assert_ne!(
            fixture.run(super::Run {
                fixtures: true,
                arguments: Some(Vec::new())
            }),
            0
        );
        let log = fixture.root.join("compiler-events");
        if failure == "install" {
            let events = fs::read_to_string(log).unwrap();
            assert_eq!(events.lines().count(), 2);
            assert!(!events.contains(" test "));
            assert!(!events.contains(" dylint "));
        } else {
            assert!(!log.exists());
        }
    }
}

#[test]
fn compiler_capacity_refusals_before_and_after_lock_release_all_loans() {
    for (before, after, checks) in [("0", "104857600", "1"), ("104857600", "0", "2")] {
        let mut fixture = Fixture::new();
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings
            .0
            .values
            .insert(("VMUX_BUILD_STORAGE_MIN_GIB").into(), ("1").into());
        settings
            .0
            .values
            .insert(("VMUX_BUILD_STORAGE_WARN_GIB").into(), ("1").into());
        settings
            .0
            .values
            .insert(("COMPILER_FREE_FIRST").into(), (before).into());
        settings
            .0
            .values
            .insert(("COMPILER_FREE_SECOND").into(), (after).into());
        assert_ne!(
            fixture.run(super::Run {
                fixtures: true,
                arguments: Some(Vec::new())
            }),
            0
        );
        assert_eq!(
            fs::read_to_string(fixture.root.join("compiler-capacity")).unwrap(),
            checks
        );
        assert!(!fixture.root.join("compiler-events").exists());
        assert!(
            target_lock::TryTargetLock::try_from((
                fixture.root.as_path(),
                fixture.root.join(".vmux/lints").as_path()
            ))
            .unwrap()
            .0
            .is_some()
        );
    }
}
