use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};

use crate::ExecutionSet;
use crate::Settings;
use crate::host_steps::{NativeReady, NativeRunner};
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
        if dispatch.is_some() || !(invocation.command == "dx.setup") {
            continue;
        }
        let interactive_mode = terminal_mode.filter(|mode| {
            mode.interactive
                && !vmux_ecs::cli::CliFlag::from((invocation, "non-interactive")).0
                && !vmux_ecs::cli::CliFlag::from((invocation, "yes")).0
        });
        let Some(terminal_mode) = interactive_mode else {
            commands.entity(entity).insert(SetupOnboarding {
                interactive: false,
                worktree: checkout.root.clone(),
                branch: vmux_ecs::cli::CliArgValue::from((invocation, "branch"))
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
            requested_branch: vmux_ecs::cli::CliArgValue::from((invocation, "branch")).0,
            mode: terminal_mode,
        }
        .run_terminal())
        {
            Ok(outcome) => outcome,
            Err(error) => {
                if let Some(signal) = crate::platform::SignalPending::from(()).0 {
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
