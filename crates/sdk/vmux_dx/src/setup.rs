use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};

use crate::ExecutionSet;
use crate::Settings;
use crate::driver;
use crate::host_steps::{NativeReady, NativeRunner};
use crate::intake;
use crate::native::Native;
use crate::native::dependencies::Doctor;
use crate::native::integration::GitHooks;
use crate::repository::Checkout;
use crate::signals::SignalDriver;
use crate::steps::{SetupHealthStep, SetupHooksStep};
use crate::tui::HudSession;
use crate::tui_render::TerminalMode;
use crate::workspace;

pub(crate) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, onboard.in_set(intake::PrepareSet::Onboard))
            .add_systems(
                Update,
                (run_hooks, run_health).in_set(ExecutionSet::RunNative),
            );
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SetupOnboarding {
    pub interactive: bool,
    pub worktree: PathBuf,
    pub branch: Option<String>,
    pub created_worktree: bool,
    pub switched_worktree: bool,
}

pub(crate) struct RequiredSetupTool(pub(crate) bool);

impl From<(&str, &str)> for RequiredSetupTool {
    fn from((platform, name): (&str, &str)) -> Self {
        if matches!(name, "cargo" | "rustup") {
            return Self(true);
        }
        if platform == "desktop" {
            Self(matches!(name, "cargo-packager" | "CEF") || name.ends_with("_bundle_app"))
        } else {
            Self(name == "dx")
        }
    }
}

type SetupCandidates<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CliInvocation,
        Option<&'static workspace::Dispatch>,
        &'static mut Checkout,
        &'static mut Settings,
        Option<&'static mut HudSession>,
    ),
    (
        With<intake::Preparing>,
        With<intake::ToolsPrepared>,
        Without<SetupOnboarding>,
        Without<CliResult>,
    ),
>;

fn onboard(mut requests: SetupCandidates, mode: Option<Res<TerminalMode>>, mut commands: Commands) {
    let terminal_mode = mode.as_deref().copied();
    for (entity, invocation, dispatch, mut checkout, mut settings, hud_session) in &mut requests {
        if dispatch.is_some() || !vmux_ecs::cli::CliInvocationOps(invocation).is("dx.setup") {
            continue;
        }
        let interactive = terminal_mode.is_some_and(|mode| mode.interactive)
            && !vmux_ecs::cli::CliInvocationOps(invocation).flag("non-interactive")
            && !vmux_ecs::cli::CliInvocationOps(invocation).flag("yes");
        if !interactive {
            commands.entity(entity).insert(SetupOnboarding {
                interactive: false,
                worktree: checkout.root.clone(),
                branch: vmux_ecs::cli::CliInvocationOps(invocation)
                    .value("branch")
                    .map(str::to_owned),
                created_worktree: false,
                switched_worktree: false,
            });
            continue;
        }
        let outcome = match driver::setup::SetupPrompt::run_terminal(
            &checkout,
            &settings.0,
            vmux_ecs::cli::CliInvocationOps(invocation).value("branch"),
            terminal_mode.unwrap(),
        ) {
            Ok(outcome) => outcome,
            Err(error) => {
                if let Some(signal) = SignalDriver::pending() {
                    commands
                        .entity(entity)
                        .insert(CliResult(Ok((128 + signal) as u8)));
                } else {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err(error.to_string())));
                }
                continue;
            }
        };
        if outcome.worktree != checkout.root {
            checkout.root = outcome.worktree.clone();
            if let Err(error) = settings.0.load(&checkout.root) {
                commands
                    .entity(entity)
                    .insert(CliResult(Err(error.to_string())));
                continue;
            }
            match crate::repository::ConfiguredTarget::try_from((
                checkout.root.as_path(),
                std::env::var_os("CARGO_TARGET_DIR").as_deref(),
                std::env::var_os("CARGO_BUILD_TARGET").as_deref(),
            )) {
                Ok(configured) => {
                    checkout.target = configured.target;
                    checkout.build_target = configured.build_target;
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliResult(Err(error.to_string())));
                    continue;
                }
            }
            settings
                .0
                .set("CARGO_TARGET_DIR", checkout.target.as_os_str());
        }
        if let Some(mut session) = hud_session
            && outcome.branch.is_some()
        {
            session.branch = outcome.branch.clone();
        }
        commands.entity(entity).insert(outcome);
    }
}

fn run_hooks(steps: NativeReady<SetupHooksStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Install Git pre-push hook",
            |checkout, env, _, _, _| GitHooks(Native::new(checkout, env)).install(),
        ) {
            break;
        }
    }
}

fn run_health(steps: NativeReady<SetupHealthStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let step = step.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Verify development environment",
            move |checkout, env, _, _, _| {
                let native = Native::new(checkout, env);
                let checks = Doctor(native.clone()).checks()?;
                let hook_installed = GitHooks(native).is_installed();
                driver::setup::SetupPrompt::verify_environment(
                    &step.platform,
                    &step.profile,
                    &step.worktree,
                    step.branch.as_deref(),
                    step.switched_worktree,
                    &checks,
                    hook_installed,
                )
            },
        ) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::process::Command;
    use std::time::{Duration, Instant};

    use vmux_ecs::{Operation, OperationState};

    use super::*;
    use crate::environment::Environment;
    use crate::policy::Policy;
    use crate::storage::Storage;
    use crate::{Accepted, Attempt, DxPlugin};

    #[test]
    fn setup_plan_schedules_hooks_and_health_only_for_interactive_onboarding() {
        for interactive in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().canonicalize().unwrap();
            let checkout = Checkout {
                root: root.clone(),
                target: root.join("target"),
                build_target: None,
            };
            let mut app = App::new();
            app.add_plugins((vmux_ecs::OperationPlugin, DxPlugin));
            let op = app
                .world_mut()
                .spawn((
                    Accepted,
                    CliInvocation {
                        command: "dx.setup".into(),
                        arguments: BTreeMap::from([
                            ("build-profile".into(), vec!["dev".into()]),
                            ("platform".into(), vec!["web".into()]),
                        ]),
                    },
                    SetupOnboarding {
                        interactive,
                        worktree: root.clone(),
                        branch: Some("my-vmux".into()),
                        created_worktree: interactive,
                        switched_worktree: interactive,
                    },
                    Operation::bundle("dx.setup").unwrap().running(),
                    Name::new("dx.setup"),
                    checkout,
                    Settings(Environment::current()),
                    Storage::new(Policy::environment().unwrap()),
                ))
                .id();
            app.update();
            let mut hooks_count = 0usize;
            let mut health_count = 0usize;
            let mut hooks_query = app
                .world_mut()
                .query_filtered::<&ChildOf, With<SetupHooksStep>>();
            for parent in hooks_query.iter(app.world()) {
                if parent.parent() == op {
                    hooks_count += 1;
                }
            }
            let mut health_query = app
                .world_mut()
                .query_filtered::<&ChildOf, With<SetupHealthStep>>();
            for parent in health_query.iter(app.world()) {
                if parent.parent() == op {
                    health_count += 1;
                }
            }
            assert_eq!(hooks_count, usize::from(interactive));
            assert_eq!(health_count, usize::from(interactive));
        }
    }

    #[test]
    fn setup_hooks_step_installs_executable_pre_push_hook() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let git = Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(["init", "-b", "main"])
            .output()
            .unwrap();
        assert!(git.status.success());
        let checkout = Checkout {
            root: root.clone(),
            target: root.join("target"),
            build_target: None,
        };
        let mut app = App::new();
        app.add_plugins((vmux_ecs::OperationPlugin, DxPlugin));
        let op = app
            .world_mut()
            .spawn((
                Accepted,
                Operation::bundle("dx.setup").unwrap().running(),
                Name::new("dx.setup"),
                checkout,
                Settings(Environment::current()),
                Storage::new(Policy::environment().unwrap()),
            ))
            .id();
        app.world_mut().spawn((
            Name::new("Install Git pre-push hook"),
            SetupHooksStep,
            OperationState::Pending,
            ChildOf(op),
            Attempt(1),
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            if let Some(CliResult(Ok(code))) = app.world().get::<CliResult>(op) {
                assert_eq!(*code, 0);
                break;
            }
            assert!(Instant::now() < deadline, "setup hooks step did not finish");
            std::thread::park_timeout(Duration::from_millis(10));
        }
        let hook = root.join(".git/hooks/pre-push");
        assert!(hook.is_file());
        let contents = std::fs::read_to_string(&hook).unwrap();
        assert!(contents.contains("scripts/hooks/pre-push"));
    }
}
