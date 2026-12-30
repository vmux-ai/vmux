use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgValue, CliFlag, CliInvocation, CliOutcome};

use crate::ExecutionSet;
use crate::Settings;
use crate::environment::ProcessEnvironment;
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::intake;
use crate::native::Native;
use crate::native::dependencies::Doctor;
use crate::native::integration::GitHooks;
use crate::repository::Checkout;
use crate::steps::{SetupHealthStep, SetupHooksStep};
use crate::tui::HudSession;
use crate::tui_render::TerminalMode;
use crate::workspace;
use prompt::{HealthSummary, OnboardingPrompt};

mod prompt;
#[cfg(test)]
mod tests;
mod worktree;

pub(crate) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ProcessEnvironment>()
            .add_systems(Update, onboard.in_set(intake::PrepareSet::Onboard))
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

fn onboard(
    mut requests: Query<
        (
            Entity,
            &CliInvocation,
            Option<&workspace::Dispatch>,
            &mut Checkout,
            &mut Settings,
            Option<&mut HudSession>,
        ),
        (
            With<intake::Preparing>,
            With<intake::ToolsPrepared>,
            Without<SetupOnboarding>,
            Without<CliOutcome>,
        ),
    >,
    mode: Query<&TerminalMode>,
    process_env: Res<ProcessEnvironment>,
    mut commands: Commands,
) {
    let terminal_mode = mode.iter().next().copied();
    for (entity, invocation, dispatch, mut checkout, mut settings, hud_session) in &mut requests {
        if dispatch.is_some() || !(invocation.command == "dx.setup") {
            continue;
        }
        let interactive_mode = terminal_mode.filter(|mode| {
            mode.interactive
                && !CliFlag::from((invocation, "non-interactive")).0
                && !CliFlag::from((invocation, "yes")).0
        });
        let Some(terminal_mode) = interactive_mode else {
            commands.entity(entity).insert(SetupOnboarding {
                interactive: false,
                worktree: checkout.root.clone(),
                branch: CliArgValue::from((invocation, "branch"))
                    .0
                    .map(str::to_owned),
                created_worktree: false,
                switched_worktree: false,
            });
            continue;
        };
        let outcome = match (OnboardingPrompt {
            root: &checkout.root,
            env: &settings.0,
            requested_branch: CliArgValue::from((invocation, "branch")).0,
            mode: terminal_mode,
        }
        .run_terminal())
        {
            Ok(outcome) => outcome,
            Err(error) => {
                if let Some(signal) = crate::platform::SignalPending::from(()).0 {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Ok((128 + signal) as u8)));
                } else {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
                }
                continue;
            }
        };
        if outcome.worktree != checkout.root {
            checkout.root = outcome.worktree.clone();
            if let Err(error) = settings.0.load(&checkout.root) {
                commands
                    .entity(entity)
                    .insert(CliOutcome(Err(error.to_string())));
                continue;
            }
            match crate::repository::ConfiguredTarget::try_from((
                checkout.root.as_path(),
                process_env.0.get("CARGO_TARGET_DIR"),
                process_env.0.get("CARGO_BUILD_TARGET"),
            )) {
                Ok(configured) => {
                    checkout.target = configured.target;
                    checkout.build_target = configured.build_target;
                }
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert(CliOutcome(Err(error.to_string())));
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

fn run_hooks(
    steps: Query<NativeStep, (With<SetupHooksStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(
            &target,
            "Install Git pre-push hook",
            |checkout, env, _, _, _| GitHooks(Native::new(checkout, env)).install(),
        ) {
            break;
        }
    }
}

fn run_health(
    steps: Query<(&SetupHealthStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let step = step.clone();
        if runner.spawn(
            &target,
            "Verify development environment",
            move |checkout, env, _, _, _| {
                let native = Native::new(checkout, env);
                let checks =
                    Vec::<(String, Result<String, String>)>::try_from(&Doctor(native.clone()))?;
                let hook_installed = GitHooks(native).is_installed();
                HealthSummary {
                    platform: &step.platform,
                    profile: &step.profile,
                    worktree: &step.worktree,
                    branch: step.branch.as_deref(),
                    switched: step.switched_worktree,
                }
                .verify_environment(&checks, hook_installed)
            },
        ) {
            break;
        }
    }
}
