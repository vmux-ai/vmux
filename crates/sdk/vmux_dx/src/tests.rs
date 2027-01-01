use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::process::{self, Command};
use std::time::{Duration, Instant};

use vmux_ecs::time::TimePlugin;
use vmux_ecs::{Cwd, OperationBundle};

use super::*;
use crate::environment::EnvVar;
use crate::steps::ResolvedIdentity;
use crate::target_lock::TryTargetLock;
use std::ffi::OsStr;

mod cargo_steps;
mod workflows;

pub(super) struct Fixture {
    pub(super) app: App,
    pub(super) directory: tempfile::TempDir,
    pub(super) operation: Entity,
    pub(super) previous: Option<Entity>,
    _permit: crate::testing::Permit,
}

#[cfg(test)]
impl Fixture {
    pub(super) fn new() -> Self {
        let permit = crate::testing::Permit::acquire();
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let target = root.join("target");
        let checkout = Checkout {
            root: root.clone(),
            target: target.clone(),
            build_target: None,
        };
        let storage = Storage::from(policy::Policy::environment().unwrap());
        let mut app = App::new();
        app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, DxPlugin));
        let operation = app
            .world_mut()
            .spawn((
                Accepted,
                OperationBundle::try_new("dx.fixture").unwrap().running(),
                Name::new("DX fixture"),
                checkout,
                Settings(Environment::default()),
                storage,
            ))
            .id();
        Self {
            _permit: permit,
            app,
            directory,
            operation,
            previous: None,
        }
    }

    pub(super) fn step(&mut self, command: &str) -> Entity {
        let work = debug::Tool {
            program: "/bin/sh".into(),
            arguments: vec!["-c".into(), command.into()],
        };
        let mut step = self.app.world_mut().spawn((
            OperationState::Pending,
            ChildOf(self.operation),
            Attempt(1),
            work,
        ));
        if let Some(previous) = self.previous {
            step.insert(Predecessor(previous));
        }
        self.previous = Some(step.id());
        step.id()
    }

    pub(super) fn result(&mut self) -> u8 {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            self.app.update();
            if let Some(CliOutcome(Ok(code))) = self.app.world().get::<CliOutcome>(self.operation) {
                return *code;
            }
            assert!(Instant::now() < deadline, "operation did not finish");
            thread::park_timeout(Duration::from_millis(10));
        }
    }

    pub(super) fn program(&self, name: &str, script: &str) -> PathBuf {
        let directory = self.directory.path().join("tools");
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
        path
    }

    pub(super) fn cargo(&mut self, arguments: &[&str]) -> Entity {
        let program = self.program("cargo", r#"
if [ "$1" = '-V' ]; then
printf 'cargo fixture 1\n'
exit 0
fi
printf '%s\n' "$@" > "$VMUX_CARGO_FIXTURE/arguments"
printf '%s|%s|%s|%s|%s|%s|%s|%s|%s|%s' "$CARGO_INCREMENTAL" "$CEF_PATH" "$CMAKE_C_COMPILER_LAUNCHER" "$CMAKE_CXX_COMPILER_LAUNCHER" "$RUSTC_WRAPPER" "$TAILWINDCSS" "$VMUX_TARGET_LOCK_TARGET" "$VMUX_BUILD_STORAGE_ROOT" "$VMUX_TARGET_LOCK_OWNER_PID" "$VMUX_DX_BIN" > "$VMUX_CARGO_FIXTURE/environment"
exit "${VMUX_CARGO_FIXTURE_EXIT:-0}"
"#);
        let rustc = self.program("rustc", "printf 'rustc fixture 1\\nhost: fixture-host\\n'");
        let root = self.directory.path().canonicalize().unwrap();
        let mut settings = self
            .app
            .world_mut()
            .get_mut::<Settings>(self.operation)
            .unwrap();
        for name in [
            "RUSTC_WRAPPER",
            "RUSTC_WORKSPACE_WRAPPER",
            "CMAKE_C_COMPILER_LAUNCHER",
            "CMAKE_CXX_COMPILER_LAUNCHER",
            "CARGO_INCREMENTAL",
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_TARGET",
            "MACOSX_DEPLOYMENT_TARGET",
            "VMUX_DX_PLATFORM",
            "VMUX_CARGO_FIXTURE_EXIT",
        ] {
            settings.0.values.remove(OsStr::new(name));
        }
        settings
            .0
            .values
            .insert(("CARGO_BIN").into(), (program.as_os_str()).into());
        settings
            .0
            .values
            .insert(("RUSTC").into(), (rustc.as_os_str()).into());
        settings.0.values.insert(
            ("PATH").into(),
            (format!("{}:/usr/bin:/bin", root.join("tools").display())).into(),
        );
        settings
            .0
            .values
            .insert(("VMUX_CARGO_FIXTURE").into(), (root.as_os_str()).into());
        settings.0.values.insert(
            ("VMUX_CEF_SDK_CACHE").into(),
            (root.join("cef-sdk").as_os_str()).into(),
        );
        settings
            .0
            .values
            .insert(("VMUX_DISABLE_SCCACHE").into(), ("1").into());
        settings
            .0
            .values
            .insert(("VMUX_BUILD_PROFILE").into(), ("dev").into());
        settings.0.values.insert(("CI").into(), ("true").into());
        self.app
            .world_mut()
            .spawn((
                cargo::Run::from(arguments),
                OperationState::Pending,
                ChildOf(self.operation),
                Attempt(1),
            ))
            .id()
    }
}

#[test]
fn lock_inheritance_uses_the_process_contract_and_rejects_configuration_overrides() {
    let mut fixture = Fixture::new();
    if env::var_os("VMUX_LOCK_BORROWER_TEST").is_some() {
        let root = PathBuf::from(env::var_os("VMUX_BUILD_STORAGE_ROOT").unwrap());
        let target = PathBuf::from(env::var_os("VMUX_TARGET_LOCK_TARGET").unwrap());
        let storage = Storage::from(policy::Policy::environment().unwrap());
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.operation)
            .insert((
                Checkout {
                    root,
                    target,
                    build_target: None,
                },
                storage,
            ));
        fixture.app.world_mut().spawn((
            debug::Acquire { inherit: true },
            OperationState::Pending,
            ChildOf(fixture.operation),
            Attempt(1),
        ));
        assert_eq!(fixture.result(), 0);
        assert!(
            fixture
                .app
                .world()
                .get::<Lease>(fixture.operation)
                .is_none()
        );
        return;
    }
    let checkout = fixture
        .app
        .world()
        .get::<Checkout>(fixture.operation)
        .unwrap()
        .clone();
    let held = TargetLock::try_from((&checkout.root, &checkout.target)).unwrap();
    let child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::lock_inheritance_uses_the_process_contract_and_rejects_configuration_overrides",
            "--nocapture",
        ])
        .env("VMUX_LOCK_BORROWER_TEST", "1")
        .env("VMUX_TARGET_LOCK_OWNER_PID", process::id().to_string())
        .env("VMUX_BUILD_STORAGE_ROOT", &checkout.root)
        .env("VMUX_TARGET_LOCK_TARGET", &checkout.target)
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert!(
        TryTargetLock::try_from((checkout.root.as_path(), checkout.target.as_path()))
            .unwrap()
            .0
            .is_none()
    );
    let mut settings = fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap();
    settings.0.values.insert(
        ("VMUX_TARGET_LOCK_OWNER_PID").into(),
        (unsafe { libc::getppid() }.to_string()).into(),
    );
    settings.0.values.insert(
        ("VMUX_BUILD_STORAGE_ROOT").into(),
        (checkout.root.as_os_str()).into(),
    );
    settings.0.values.insert(
        ("VMUX_TARGET_LOCK_TARGET").into(),
        (checkout.target.as_os_str()).into(),
    );
    fixture.app.world_mut().spawn((
        debug::Acquire { inherit: true },
        OperationState::Pending,
        ChildOf(fixture.operation),
        Attempt(1),
    ));
    for _ in 0..4 {
        fixture.app.update();
    }
    assert!(
        fixture
            .app
            .world()
            .get::<CliOutcome>(fixture.operation)
            .is_none()
    );
    drop(held);
    assert_eq!(fixture.result(), 0);
}

#[test]
fn typed_tool_uses_the_selected_program_and_website_working_directory() {
    let mut fixture = Fixture::new();
    let root = fixture.directory.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("website")).unwrap();
    let mut settings = fixture
        .app
        .world_mut()
        .get_mut::<Settings>(fixture.operation)
        .unwrap();
    settings
        .0
        .values
        .insert(("DX_BIN").into(), ("/bin/sh").into());
    settings
        .0
        .values
        .insert(("VMUX_TOOL_PROBE_ROOT").into(), (root.as_os_str()).into());
    fixture.app.world_mut().spawn((
        debug::Tool {
            program: "dx".into(),
            arguments: vec![
                "-c".into(),
                "pwd > \"$VMUX_TOOL_PROBE_ROOT/selected-cwd\"".into(),
                "--platform".into(),
                "web".into(),
            ],
        },
        OperationState::Pending,
        ChildOf(fixture.operation),
        Attempt(1),
    ));
    assert_eq!(fixture.result(), 0);
    assert_eq!(
        fs::read_to_string(root.join("selected-cwd"))
            .unwrap()
            .trim(),
        root.join("website").display().to_string()
    );
}
#[test]
fn reparented_completion_cannot_mutate_an_unrelated_command() {
    let mut fixture = Fixture::new();
    let step = fixture.step("exit 99");
    let mut environment = Environment::default();
    environment
        .values
        .remove(OsStr::new("APPLE_SIGNING_IDENTITY"));
    let unrelated = fixture
        .app
        .world_mut()
        .spawn((
            Accepted,
            OperationBundle::try_new("dx.unrelated").unwrap().running(),
            Settings(environment),
        ))
        .id();
    fixture.app.world_mut().entity_mut(step).insert((
        Running,
        Started {
            context: fixture.operation,
            attempt: 1,
        },
        ChildOf(unrelated),
    ));
    fixture
        .app
        .world_mut()
        .entity_mut(step)
        .insert(ResolvedIdentity("foreign identity".into()));
    fixture.app.world_mut().write_message(Completion {
        entity: step,
        context: fixture.operation,
        attempt: 1,
        result: Ok(()),
    });
    fixture.app.update();
    assert!(
        EnvVar::from((
            &fixture.app.world().get::<Settings>(unrelated).unwrap().0,
            "APPLE_SIGNING_IDENTITY"
        ))
        .0
        .is_none()
    );
    assert!(fixture.app.world().get::<CliOutcome>(unrelated).is_none());
    assert!(matches!(
        fixture.app.world().get::<CliOutcome>(fixture.operation),
        Some(CliOutcome(Err(_)))
    ));
}

#[test]
fn canceled_admission_reports_cancellation_when_its_storage_receipt_arrives() {
    let mut fixture = Fixture::new();
    let context = fixture
        .app
        .world_mut()
        .spawn((Admitting, OperationState::Canceled))
        .id();
    let guard = fixture
        .app
        .world_mut()
        .spawn((
            Step,
            Admission,
            Started {
                context,
                attempt: 1,
            },
            Attempt(1),
            Cwd(fixture.directory.path().to_owned()),
            Running,
            OperationState::Running,
            ChildOf(context),
        ))
        .id();
    fixture.app.world_mut().write_message(Completion {
        entity: guard,
        context,
        attempt: 1,
        result: Ok(()),
    });
    fixture.app.update();
    assert!(matches!(
        fixture.app.world().get::<CliOutcome>(context),
        Some(CliOutcome(Ok(143)))
    ));
}

#[test]
fn detached_or_changed_admission_reports_to_its_original_unaccepted_command() {
    for (detach, state) in [
        (true, OperationState::Running),
        (false, OperationState::Running),
        (true, OperationState::Canceled),
        (false, OperationState::Canceled),
    ] {
        let mut fixture = Fixture::new();
        let context = fixture.app.world_mut().spawn((Admitting, state)).id();
        let guard = fixture
            .app
            .world_mut()
            .spawn((
                Step,
                Admission,
                Started {
                    context,
                    attempt: 1,
                },
                Attempt(1),
                Cwd(fixture.directory.path().to_owned()),
                Running,
                OperationState::Running,
                ChildOf(context),
            ))
            .id();
        if detach {
            fixture
                .app
                .world_mut()
                .entity_mut(guard)
                .remove::<ChildOf>();
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(guard)
                .remove::<Attempt>();
        }
        fixture.app.world_mut().write_message(Completion {
            entity: guard,
            context,
            attempt: 1,
            result: Err(Failure::from("native admission failed")),
        });
        fixture.app.update();
        assert!(matches!(
            fixture.app.world().get::<CliOutcome>(context),
            Some(CliOutcome(Err(_)))
        ));
        assert!(fixture.app.world().get::<Admitting>(context).is_none());
        assert!(fixture.app.world().get_entity(guard).is_err());
    }
}
