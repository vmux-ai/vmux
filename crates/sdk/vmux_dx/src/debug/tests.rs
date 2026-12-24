use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy_app::App;
use sha2::{Digest, Sha256};
use vmux_ecs::cli::CliResult;
use vmux_ecs::{OperationBundle, OperationState, Order};

use super::requests::*;
use super::state::*;
use super::*;
use crate::Settings;
use crate::debug::jobs::FlightPending;
use crate::debug::jobs::*;
use crate::environment::Environment;
use crate::policy::Policy;
use crate::repository::Checkout;
use crate::storage::Storage;

pub(super) struct Fixture {
    _directory: tempfile::TempDir,
    pub(super) app: App,
    pub(super) root: PathBuf,
    pub(super) target: PathBuf,
    pub(super) operation: Entity,
    _permit: crate::testing::Permit,
}

#[cfg(test)]
impl Fixture {
    pub(super) fn new() -> Self {
        let permit = crate::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let target = root.join("target");
        fs::create_dir_all(target.join("debug")).unwrap();
        let packaging = root.join("packaging/macos");
        fs::create_dir_all(&packaging).unwrap();
        for name in [
            "Vmux.icns",
            "tray.png",
            "Vmux.entitlements",
            "VmuxDev.entitlements",
            "usage-descriptions.plist",
            "dmg-background.png",
        ] {
            fs::write(packaging.join(name), b"fixture asset").unwrap();
        }
        for name in [
            "Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png",
            "Info.plist",
            "LaunchScreen.storyboard",
            "PrivacyInfo.xcprivacy",
            "Vmux.entitlements",
        ] {
            let path = root.join("packaging/ios").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"fixture asset").unwrap();
        }
        let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .unwrap();
        fs::copy(repo_root.join("vmux.toml"), root.join("vmux.toml")).unwrap();
        let bin = root.join("bin");
        fs::create_dir_all(&bin).unwrap();
        for (name, body) in [
            ("codesign", "#!/bin/sh\nexit 0\n"),
            ("open", "#!/bin/sh\nprintf opened > \"$TEST_ROOT/opened\"\n"),
        ] {
            let path = bin.join(name);
            fs::write(&path, body).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let checkout = Checkout {
            root: root.clone(),
            target: target.clone(),
            build_target: None,
        };
        let mut environment = Environment::current();
        environment.set("VMUX_BUILD_STORAGE_MIN_GIB", "0");
        environment.set("VMUX_BUILD_STORAGE_WARN_GIB", "0");
        environment.set("PATH", format!("{}:/usr/bin:/bin", bin.display()));
        environment.set("TEST_ROOT", root.as_os_str());
        let storage = Storage::new(Policy::configured(&environment).unwrap());
        let mut app = App::new();
        app.add_plugins((
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            vmux_feature::RegistryPlugin,
            crate::DxPlugin,
        ));
        let operation = app
            .world_mut()
            .spawn((
                crate::Accepted,
                checkout,
                Settings(environment),
                storage,
                OperationState::Running,
            ))
            .id();
        Self {
            _permit: permit,
            _directory: directory,
            app,
            root,
            target,
            operation,
        }
    }

    pub(super) fn run<B: bevy_ecs::bundle::Bundle>(&mut self, work: B) -> u8 {
        self.app
            .world_mut()
            .entity_mut(self.operation)
            .remove::<CliResult>()
            .insert(OperationState::Running);
        self.app.world_mut().spawn((
            crate::Step,
            work,
            crate::Attempt(1),
            OperationState::Pending,
            ChildOf(self.operation),
        ));
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.app.update();
            if let Some(result) = self.app.world().get::<CliResult>(self.operation) {
                return result.0.as_ref().copied().unwrap_or(1);
            }
            assert!(Instant::now() < deadline, "debug operation did not finish");
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }

    fn compiler(&mut self) {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("lints");
        let library = self.root.join("crates/sdk/vmux_dx/lints");
        fs::create_dir_all(&library).unwrap();
        for file in ["rust-toolchain.toml", "tool-versions.toml"] {
            fs::copy(source.join(file), library.join(file)).unwrap();
        }
        for tool in ["cargo", "rustup"] {
            let path = self.root.join("bin").join(tool);
            fs::write(&path, r#"#!/bin/sh
printf '%s|%s|%s|%s|%s|%s\n' "$*" "$PWD" "$CARGO_TARGET_DIR" "$CARGO_BUILD_TARGET" "$RUSTFLAGS" "$DYLINT_DRIVER_PATH" >> "$TEST_ROOT/compiler-events"
if [ "$1" = +nightly-2026-08-20 ] && [ "$2" = install ] && [ "$COMPILER_FAIL_INSTALL" = 1 ]; then exit 23; fi
"#).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path = self.root.join("bin/df");
        fs::write(&path, r#"#!/bin/sh
if [ ! -f "$TEST_ROOT/compiler-capacity" ]; then
  printf 1 > "$TEST_ROOT/compiler-capacity"
  blocks="${COMPILER_FREE_FIRST:-104857600}"
else
  printf 2 > "$TEST_ROOT/compiler-capacity"
  blocks="${COMPILER_FREE_SECOND:-104857600}"
fi
printf 'Filesystem 1024-blocks Used Available Capacity Mounted\nfixture 209715200 0 %s 0%% /\n' "$blocks"
"#).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        let mut settings = self
            .app
            .world_mut()
            .get_mut::<Settings>(self.operation)
            .unwrap();
        settings.0.set("CARGO_BIN", self.root.join("bin/cargo"));
        settings.0.set("RUSTUP_BIN", self.root.join("bin/rustup"));
        settings
            .0
            .set("CARGO_BUILD_TARGET", "wasm32-unknown-unknown");
        settings.0.set("RUSTFLAGS", "inherited flags");
    }

    fn io_owner(&mut self) -> Entity {
        let checkout = self
            .app
            .world()
            .get::<Checkout>(self.operation)
            .unwrap()
            .clone();
        let settings = self
            .app
            .world()
            .get::<Settings>(self.operation)
            .unwrap()
            .clone();
        self.app
            .world_mut()
            .spawn((
                Clear,
                Captured {
                    root: self.operation,
                    attempt: 1,
                },
                crate::Attempt(1),
                crate::Running,
                Root(self.operation),
                Owner(self.operation),
                ClearPhase::Finish,
                Sequence(0),
                checkout,
                settings,
                ChildOf(self.operation),
            ))
            .id()
    }

    fn settle_io(&mut self, owner: Entity) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.app.update();
            if self.app.world().get::<Sent>(owner).is_some() {
                return;
            }
            assert!(Instant::now() < deadline, "typed IO did not finish");
            std::thread::park_timeout(Duration::from_millis(10));
        }
    }

    fn service_probe(&self) {
        let source = self.root.join("service_probe.rs");
        fs::write(
            &source,
            r#"fn main() {
    let root = std::path::PathBuf::from(std::env::var_os("TEST_ROOT").unwrap());
    let mut arguments = Vec::new();
    for argument in std::env::args().skip(1) { arguments.push(argument); }
    let library = std::env::var("DYLD_LIBRARY_PATH").unwrap_or_default();
    std::fs::write(root.join("stopped"), format!("{}\n{library}\n", arguments.join(" "))).unwrap();
}"#,
        )
        .unwrap();
        let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| OsString::from("rustc"));
        let status = std::process::Command::new(compiler)
            .arg("--edition=2024")
            .arg(&source)
            .arg("-o")
            .arg(self.target.join("debug/vmux"))
            .status()
            .unwrap();
        assert!(status.success(), "service probe compilation failed");
    }

    pub(super) fn executable(&self, path: &Path, bytes: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn signature(&mut self, source: &Path, binary: &Path) -> Entity {
        let checkout = self
            .app
            .world()
            .get::<Checkout>(self.operation)
            .unwrap()
            .clone();
        let mut settings = self
            .app
            .world()
            .get::<Settings>(self.operation)
            .unwrap()
            .clone();
        settings.0.set("APPLE_SIGNING_IDENTITY", "fixture");
        let owner = self
            .app
            .world_mut()
            .spawn((
                Signature {
                    path: binary.to_owned(),
                    binary: binary.to_owned(),
                    stamp: binary.with_extension("signed"),
                    identifier: None,
                    suffix: String::new(),
                },
                Captured {
                    root: self.operation,
                    attempt: 1,
                },
                crate::Attempt(1),
                crate::Running,
                Root(self.operation),
                Owner(self.operation),
                SignaturePhase::Start,
                Sequence(0),
                Sources,
                checkout,
                settings,
                ChildOf(self.operation),
            ))
            .id();
        if source != binary {
            self.app
                .world_mut()
                .entity_mut(owner)
                .insert(CopyFrom(source.to_owned()));
        }
        self.app
            .world_mut()
            .spawn((Input(source.to_owned()), Order(0), ChildOf(owner)));
        self.settle_io(owner);
        owner
    }
}

#[test]
fn signing_refuses_a_source_changed_after_the_binary_was_copied() {
    let mut fixture = Fixture::new();
    let source = fixture.root.join("source");
    let binary = fixture.root.join("signed-output");
    fs::write(&source, b"first version").unwrap();
    fixture.executable(
        &fixture.root.join("bin/codesign"),
        br#"#!/bin/sh
if [ "$1" = --verify ]; then printf 'new version' > "$TEST_ROOT/source"; fi
exit 0
"#,
    );
    let owner = fixture.signature(&source, &binary);
    assert!(fixture.app.world().get::<Failed>(owner).is_some());
    assert!(!binary.with_extension("signed").exists());
    assert_eq!(fs::read(&binary).unwrap(), b"first version");
}

#[test]
fn inplace_signing_keeps_a_cache_hit_after_codesign_changes_the_binary() {
    let mut fixture = Fixture::new();
    let binary = fixture.root.join("signed-output");
    fs::write(&binary, b"first version").unwrap();
    fixture.executable(
        &fixture.root.join("bin/codesign"),
        br#"#!/bin/sh
if [ "$1" = --force ]; then
    for argument do target=$argument; done
    printf 'signature' >> "$target"
    printf 'signed\n' >> "$TEST_ROOT/signatures"
fi
exit 0
"#,
    );
    let first = fixture.signature(&binary, &binary);
    assert!(fixture.app.world().get::<Failed>(first).is_none());
    let second = fixture.signature(&binary, &binary);
    assert!(fixture.app.world().get::<Failed>(second).is_none());
    assert_eq!(
        fs::read_to_string(fixture.root.join("signatures")).unwrap(),
        "signed\n"
    );
}

#[test]
fn replaced_signature_inputs_do_not_adopt_an_old_entitys_digest_at_the_same_order() {
    let mut fixture = Fixture::new();
    let first = fixture.root.join("first");
    let current = fixture.root.join("current");
    let stamp = fixture.root.join("current.signed");
    fs::write(&first, b"old input").unwrap();
    fs::write(&current, b"current input").unwrap();
    fixture.executable(
        &fixture.root.join("bin/codesign"),
        b"#!/bin/sh\nprintf signed > \"$TEST_ROOT/signed\"\n",
    );
    let checkout = fixture
        .app
        .world()
        .get::<Checkout>(fixture.operation)
        .unwrap()
        .clone();
    let mut settings = fixture
        .app
        .world()
        .get::<Settings>(fixture.operation)
        .unwrap()
        .clone();
    settings.0.set("APPLE_SIGNING_IDENTITY", "fixture");
    let owner = fixture
        .app
        .world_mut()
        .spawn((
            Signature {
                path: current.clone(),
                binary: current.clone(),
                stamp: stamp.clone(),
                identifier: None,
                suffix: String::new(),
            },
            Captured {
                root: fixture.operation,
                attempt: 1,
            },
            crate::Attempt(1),
            crate::Running,
            Root(fixture.operation),
            Owner(fixture.operation),
            SignaturePhase::Inputs,
            Sequence(2),
            Sources,
            checkout,
            settings,
            ChildOf(fixture.operation),
        ))
        .id();
    let previous = fixture
        .app
        .world_mut()
        .spawn((Input(first.clone()), Order(0), ChildOf(owner)))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(previous)
        .remove::<Input>();
    let input = fixture
        .app
        .world_mut()
        .spawn((Input(current.clone()), Order(0), ChildOf(owner)))
        .id();
    let old = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("dx.debug.io").unwrap(),
            Io,
            HashFile(first),
            ForInput(previous),
            Order(0),
            ChildOf(owner),
        ))
        .id();
    let entitlements = fixture
        .app
        .world_mut()
        .spawn((
            OperationBundle::try_new("dx.debug.io").unwrap(),
            Io,
            HashFile(fixture.root.join("packaging/macos/VmuxDev.entitlements")),
            EntitlementsSlot,
            Order(1),
            ChildOf(owner),
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        fixture.app.update();
        if [old, entitlements].into_iter().all(|entity| {
            fixture.app.world().get::<OperationState>(entity) == Some(&OperationState::Succeeded)
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "old input receipt did not settle"
        );
        std::thread::park_timeout(Duration::from_millis(10));
    }
    assert!(
        !fixture.root.join("signed").exists(),
        "an old digest started signing the replacement input"
    );
    fixture.app.world_mut().spawn((
        OperationBundle::try_new("dx.debug.io").unwrap(),
        Io,
        HashFile(current),
        ForInput(input),
        Order(2),
        ChildOf(owner),
    ));
    fixture.settle_io(owner);
    assert!(fixture.root.join("signed").exists());
    assert!(stamp.is_file());
}

#[test]
fn web_run_keeps_the_stylesheet_worker_until_server_exit_and_releases_it_before_completion() {
    let mut fixture = Fixture::new();
    fs::create_dir_all(fixture.root.join("website")).unwrap();
    let tailwind = fixture.root.join("bin/tailwind");
    let server = fixture.root.join("bin/server");
    fixture.executable(&tailwind, b"#!/bin/sh\nprintf '%s' $$ > \"$TEST_ROOT/tailwind.pending\"\nmv \"$TEST_ROOT/tailwind.pending\" \"$TEST_ROOT/tailwind.pid\"\nexec sleep 30\n");
    fixture.executable(&server, b"#!/bin/sh\ni=0\nwhile [ ! -s \"$TEST_ROOT/tailwind.pid\" ]; do i=$((i+1)); [ $i -lt 100 ] || exit 9; sleep 0.01; done\ntest -s \"$TEST_ROOT/tailwind.pid\" || exit 9\nkill -0 \"$(cat \"$TEST_ROOT/tailwind.pid\")\" || exit 10\nprintf '%s' \"$*\" > \"$TEST_ROOT/served\"\n");
    {
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings.0.set("TAILWINDCSS_BIN", tailwind.as_os_str());
        settings.0.set("DX_BIN", server.as_os_str());
    }
    assert_eq!(
        fixture.run(Run {
            profile: "dev".into(),
            platform: "web".into(),
            allow_build: false,
        }),
        0
    );
    assert_eq!(
        fs::read_to_string(fixture.root.join("served")).unwrap(),
        "serve --platform web"
    );
    let pid: i32 = fs::read_to_string(fixture.root.join("tailwind.pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(
        unsafe { libc::kill(pid, 0) },
        -1,
        "the stylesheet worker survived completion"
    );
}

#[test]
fn stop_uses_the_accepted_rustc_library_path_before_invoking_the_service() {
    let mut fixture = Fixture::new();
    let rustc = fixture.root.join("bin/rustc");
    fixture.executable(&rustc, b"#!/bin/sh\nprintf '%s\\n' \"$TEST_ROOT/stdlib\"\n");
    fixture.service_probe();
    fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap()
        .0
        .set("RUSTC", rustc.as_os_str());
    let other = fixture.app.world_mut().spawn(OperationState::Running).id();
    let complete = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flight = crate::debug::jobs::Flight(complete.clone());
    let held = Arc::new(crate::debug::jobs::Guard::new(
        None,
        Vec::new(),
        complete,
        std::task::Waker::noop().clone(),
        None,
    ));
    fixture.app.world_mut().spawn((Root(other), flight.clone()));
    assert_eq!(fixture.run(Stop), 0);
    assert!(
        FlightPending::from(&flight).0,
        "Stop released an unrelated native operation"
    );
    drop(held);
    let stopped = fs::read_to_string(fixture.root.join("stopped")).unwrap();
    let mut lines = stopped.lines();
    assert_eq!(lines.next(), Some("service stop"));
    let expected = format!(
        "{}:{}:",
        fixture.root.join("stdlib").display(),
        fixture.target.join("debug/deps").display()
    );
    assert!(lines.next().unwrap().starts_with(&expected), "{stopped}");
}

#[test]
fn a_second_typed_request_cannot_replace_an_accepted_workflow() {
    let mut fixture = Fixture::new();
    let ready = fixture.target.join("debug/.vmux-dev-ready");
    fs::write(&ready, b"old readiness").unwrap();
    let original = fixture
        .app
        .world()
        .get::<Settings>(fixture.operation)
        .unwrap()
        .0
        .get("APPLE_SIGNING_IDENTITY")
        .map(OsString::from);
    let step = fixture
        .app
        .world_mut()
        .spawn((
            Clear,
            crate::Attempt(1),
            OperationState::Pending,
            ChildOf(fixture.operation),
        ))
        .id();
    fixture.app.update();
    fixture
        .app
        .world_mut()
        .get_mut::<Settings>(step)
        .unwrap()
        .0
        .set("APPLE_SIGNING_IDENTITY", "injected-second-request");
    fixture.app.world_mut().trigger(Requested {
        entity: step,
        request: IdentityRequest { print: false },
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        fixture.app.update();
        if let Some(result) = fixture.app.world().get::<CliResult>(fixture.operation) {
            assert_eq!(result.0.as_ref().copied().unwrap(), 0);
            break;
        }
        assert!(
            Instant::now() < deadline,
            "accepted workflow did not finish"
        );
        std::thread::park_timeout(Duration::from_millis(10));
    }
    assert!(
        !ready.exists(),
        "the original readiness invalidation was bypassed"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<Settings>(fixture.operation)
            .unwrap()
            .0
            .get("APPLE_SIGNING_IDENTITY")
            .map(OsString::from),
        original
    );
}

#[test]
fn compiler_request_sequences_tools_and_clears_product_compiler_context() {
    let mut fixture = Fixture::new();
    fixture.compiler();
    assert_eq!(
        fixture.run(crate::compiler_lint::Run {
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
        fixture.compiler();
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
                std::os::unix::fs::symlink(&outside, fixture.root.join(".vmux")).unwrap();
            }
            "install" => fixture
                .app
                .world_mut()
                .get_mut::<Settings>(fixture.operation)
                .unwrap()
                .0
                .set("COMPILER_FAIL_INSTALL", "1"),
            _ => unreachable!(),
        }
        assert_ne!(
            fixture.run(crate::compiler_lint::Run {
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
        fixture.compiler();
        let mut settings = fixture
            .app
            .world_mut()
            .get_mut::<Settings>(fixture.operation)
            .unwrap();
        settings.0.set("VMUX_BUILD_STORAGE_MIN_GIB", "1");
        settings.0.set("VMUX_BUILD_STORAGE_WARN_GIB", "1");
        settings.0.set("COMPILER_FREE_FIRST", before);
        settings.0.set("COMPILER_FREE_SECOND", after);
        assert_ne!(
            fixture.run(crate::compiler_lint::Run {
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
            crate::target_lock::TargetLock::try_acquire(
                &fixture.root,
                &fixture.root.join(".vmux/lints")
            )
            .unwrap()
            .is_some()
        );
    }
}

#[test]
fn typed_io_preserves_dependency_order_and_releases_temporary_files_before_completion() {
    let mut fixture = Fixture::new();
    let owner = fixture.io_owner();
    let path = fixture.root.join("ordered-io");
    let world = fixture.app.world_mut();
    let write = world
        .spawn((
            OperationBundle::try_new("dx.debug.io").unwrap(),
            Io,
            WriteFile(path.clone(), b"updated".to_vec()),
            (),
            Order(0),
            ChildOf(owner),
        ))
        .id();
    let read = world
        .spawn((
            OperationBundle::try_new("dx.debug.io").unwrap(),
            Io,
            ReadFile(path.clone()),
            (),
            Order(1),
            ChildOf(owner),
            After(write),
        ))
        .id();
    let hash = world
        .spawn((
            OperationBundle::try_new("dx.debug.io").unwrap(),
            Io,
            HashFile(path.clone()),
            BinarySlot,
            Order(2),
            ChildOf(owner),
            After(read),
        ))
        .id();
    fixture.settle_io(owner);
    let world = fixture.app.world();
    assert_eq!(world.get::<FileBytes>(read).unwrap().0, b"updated");
    assert_eq!(
        world.get::<FileDigest>(hash).unwrap().0,
        format!("{:x}", Sha256::digest(b"updated"))
    );
    for entity in [write, read, hash] {
        assert_eq!(
            world.get::<OperationState>(entity),
            Some(&OperationState::Succeeded)
        );
        assert!(!FlightPending::from(world.get::<Flight>(entity).unwrap()).0);
    }
    assert!(!path.exists());
}

#[test]
fn executable_snapshot_survives_removing_the_compiler_output() {
    let mut fixture = Fixture::new();
    let source = fixture.target.join("debug/provider");
    let bytes = b"#!/bin/sh\nprintf 'independent fixture'\n";
    fixture.executable(&source, bytes);
    assert_eq!(
        fixture.run(Snapshot {
            binary: "provider".into()
        }),
        0
    );
    let executable = fixture
        .app
        .world()
        .get::<crate::workspace::metadata::Executable>(fixture.operation)
        .unwrap();
    fs::remove_file(source).unwrap();
    assert_eq!(fs::read(executable.path.as_path()).unwrap(), bytes);
    assert_ne!(
        fs::metadata(executable.path.as_path())
            .unwrap()
            .permissions()
            .mode()
            & 0o111,
        0
    );
}

#[test]
fn executable_snapshot_revalidates_the_opened_source_after_inspection() {
    for replacement in ["fifo", "oversized", "non-executable"] {
        let mut fixture = Fixture::new();
        let source = fixture.target.join("debug/provider");
        fixture.executable(&source, b"valid initial executable");
        let path = source.clone();
        fixture
            .app
            .add_observer(move |request: On<Add<CloneExecutable>>| {
                let _ = request;
                match replacement {
                    "fifo" => {
                        fs::remove_file(&path).unwrap();
                        let name =
                            std::ffi::CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
                        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o755) }, 0);
                    }
                    "oversized" => {
                        fs::OpenOptions::new()
                            .write(true)
                            .open(&path)
                            .unwrap()
                            .set_len(65 * 1024 * 1024)
                            .unwrap();
                    }
                    "non-executable" => {
                        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
                    }
                    _ => unreachable!(),
                }
            });
        let deadline = Instant::now();
        assert_ne!(
            fixture.run(Snapshot {
                binary: "provider".into()
            }),
            0
        );
        assert!(deadline.elapsed() < Duration::from_secs(3));
        assert!(
            fixture
                .app
                .world()
                .get::<crate::workspace::metadata::Executable>(fixture.operation)
                .is_none()
        );
    }
}

#[test]
fn published_readiness_covers_all_binaries_and_refuses_tampering_before_launch() {
    let mut fixture = Fixture::new();
    let debug = fixture.target.join("debug");
    for name in ["vmux", "vmux_vm", "vmux_service", "vmux_desktop"] {
        fixture.executable(&debug.join(name), name.as_bytes());
    }
    if cfg!(target_os = "macos") {
        fixture.executable(
            &debug.join("Vmux Dev.app/Contents/MacOS/vmux_desktop"),
            b"vmux_desktop",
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
    let mut count = 0;
    for line in lines {
        let (hash, path) = line.split_once("  ").unwrap();
        assert_eq!(
            hash,
            format!("{:x}", Sha256::digest(fs::read(path).unwrap()))
        );
        count += 1;
    }
    assert_eq!(count, if cfg!(target_os = "macos") { 6 } else { 4 });
    fixture.executable(&debug.join("vmux_desktop"), b"changed executable");
    assert_ne!(
        fixture.run(Run {
            profile: "dev".into(),
            platform: "desktop".into(),
            allow_build: true,
        }),
        0
    );
    assert!(!fixture.root.join("opened").exists());
}

#[test]
fn conflicting_running_app_matches_only_different_bundles_of_the_same_profile() {
    let dev = Run {
        profile: "dev".into(),
        platform: "desktop".into(),
        allow_build: false,
    };
    let local = Run {
        profile: "local".into(),
        platform: "desktop".into(),
        allow_build: false,
    };
    let target_dev = PathBuf::from("/worktrees/vmux-menu/target/debug/Vmux Dev.app");
    let ps = "\
  101 /worktrees/other/target/debug/Vmux Dev.app/Contents/MacOS/vmux_desktop\n\
  202 /worktrees/other/target/release/Vmux (1234abc).app/Contents/MacOS/vmux_desktop\n\
  303 /Applications/Vmux.app/Contents/MacOS/vmux_desktop\n";
    assert_eq!(
        super::requests::ConflictingRunningApp::from((
            &dev,
            "Vmux",
            "vmux_desktop",
            target_dev.as_path(),
            ps
        ))
        .0,
        Some((
            101,
            PathBuf::from("/worktrees/other/target/debug/Vmux Dev.app")
        ))
    );
    assert_eq!(
        super::requests::ConflictingRunningApp::from((
            &dev,
            "Vmux",
            "vmux_desktop",
            Path::new("/worktrees/other/target/debug/Vmux Dev.app"),
            ps
        ))
        .0,
        None
    );
    assert_eq!(
        super::requests::ConflictingRunningApp::from((
            &local,
            "Vmux",
            "vmux_desktop",
            Path::new("/worktrees/main/target/release/Vmux (9999999).app"),
            ps
        ))
        .0,
        Some((
            202,
            PathBuf::from("/worktrees/other/target/release/Vmux (1234abc).app")
        ))
    );
    assert_eq!(
        super::requests::ConflictingRunningApp::from((
            &dev,
            "Vmux",
            "vmux_desktop",
            target_dev.as_path(),
            "202 /worktrees/other/target/release/Vmux (1234abc).app/Contents/MacOS/vmux_desktop\n"
        ))
        .0,
        None
    );
}
