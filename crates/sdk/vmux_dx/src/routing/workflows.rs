use super::PlanFilter;
use super::PlanRow;
use super::Planned;
use super::PushPassthroughStep;
use super::PushRequest;
use super::PushStep;
use super::RouteStep;
use crate::cargo;
use crate::debug;
use crate::project_config::DxProjectConfig;
use crate::repository::Checkout;
use crate::serve::ServePlatform;
use crate::setup::SetupOnboarding;
use crate::steps::AutoTailwindStep;
use crate::steps::BinaryenStep;
use crate::steps::BundleStep;
use crate::steps::CompilerLintStep;
use crate::steps::CssStep;
use crate::steps::DioxusStep;
use crate::steps::DoctorStep;
use crate::steps::HelperStep;
use crate::steps::NativeToolsStep;
use crate::steps::PackageToolsStep;
use crate::steps::ResetLayoutStep;
use crate::steps::SeedStep;
use crate::steps::SetupHealthStep;
use crate::steps::SetupHooksStep;
use crate::steps::SimulatorStep;
use crate::steps::StorageCheckStep;
use crate::steps::TailwindStep;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliFlag, CliOutcome};

pub(super) struct WorkflowsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Session,
    Verify,
    Environment,
}

impl bevy_app::Plugin for WorkflowsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (Phase::Session, Phase::Verify, Phase::Environment)
                .chain()
                .in_set(RouteStep::Workflows),
        )
        .add_systems(
            Update,
            (
                (plan_run, plan_stop, plan_reset_layout)
                    .chain()
                    .in_set(Phase::Session),
                (plan_test, plan_lint, plan_release)
                    .chain()
                    .in_set(Phase::Verify),
                (plan_doctor, plan_setup).chain().in_set(Phase::Environment),
            ),
        );
    }
}

fn plan_run(
    operations: Query<PlanRow, PlanFilter>,
    checkouts: Query<&Checkout>,
    mut commands: Commands,
) {
    for row in &operations {
        let website_serve = checkouts.get(row.entity).is_ok_and(|checkout| {
            ServePlatform::try_from((row.invocation, checkout.root.as_path())).is_ok()
        });
        let profile = if website_serve {
            "dev"
        } else {
            CliArgValue::from((row.invocation, "build-profile"))
                .0
                .unwrap_or("dev")
        };
        let platform = if website_serve {
            "web"
        } else {
            CliArgValue::from((row.invocation, "platform"))
                .0
                .unwrap_or("desktop")
        };
        if !(row.dispatch.is_none()
            && !row.auto_build
            && ((row.invocation.command == "dx.run") || website_serve))
        {
            continue;
        }
        let no_build = CliFlag::from((row.invocation, "no-build")).0;
        if platform != "desktop" && no_build {
            commands.entity(row.entity).insert((
                OperationState::Failed,
                CliOutcome(Err(format!(
                    "--no-build is only supported for desktop runs, not {platform}"
                ))),
            ));
            continue;
        }

        commands.queue(PushRequest {
            owner: row.entity,
            name: "Acquire target lock",
            passthrough: false,
            request: debug::Acquire { inherit: true },
        });
        if platform != "desktop" {
            commands.queue(PushStep::from((
                row.entity,
                "Prepare Dioxus tools",
                DioxusStep(platform.into()),
            )));
            if platform == "web" {
                commands.queue(PushStep::from((
                    row.entity,
                    "Prepare wasm optimizer",
                    BinaryenStep,
                )));
                commands.queue(PushStep::from((
                    row.entity,
                    "Prepare stylesheet compiler",
                    TailwindStep,
                )));
                commands.queue(PushStep::from((row.entity, "Build stylesheet", CssStep)));
            }
            if platform == "ios" {
                commands.queue(PushStep::from((
                    row.entity,
                    "Prepare simulator",
                    SimulatorStep,
                )));
            }
            if platform == "ios" || platform == "android" {
                commands.queue(PushStep::from((
                    row.entity,
                    "Build Tailwind stylesheet",
                    AutoTailwindStep {
                        platform: platform.into(),
                        minify: profile != "dev",
                    },
                )));
            }
        }
        let (name, passthrough, allow_build) = if platform == "desktop" {
            ("Launch desktop app", false, !no_build)
        } else {
            ("Run artifact", true, false)
        };
        commands.queue(PushRequest {
            owner: row.entity,
            name,
            passthrough,
            request: debug::Run {
                profile: profile.into(),
                platform: platform.into(),
                allow_build,
            },
        });

        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_stop(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.stop")) {
            continue;
        }
        commands.queue(PushRequest {
            owner: row.entity,
            name: "Stop development service",
            passthrough: false,
            request: debug::Stop,
        });
        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_reset_layout(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.reset-layout")) {
            continue;
        }
        commands.queue(PushStep::from((
            row.entity,
            "Reset layout files",
            ResetLayoutStep,
        )));
        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_release(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let is_release = (row.invocation.command == "dx.release")
            || (row.invocation.command == "dx.checks.release");
        if !(row.dispatch.is_none() && is_release) {
            continue;
        }
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .map(str::to_owned);
        let skip_checks = CliFlag::from((row.invocation, "skip-checks")).0;
        if !skip_checks {
            commands.queue(PushRequest {
                owner: row.entity,
                name: "Acquire target lock",
                passthrough: false,
                request: debug::Acquire { inherit: true },
            });
            commands.queue(PushStep::from((row.entity, "Seed target cache", SeedStep)));
            commands.queue(PushRequest {
                owner: row.entity,
                name: "Check formatting",
                passthrough: true,
                request: cargo::Run::from(&["fmt", "--all", "--", "--check"]),
            });
            commands.queue(PushRequest {
                owner: row.entity,
                name: "Run workspace tests",
                passthrough: true,
                request: cargo::Run::from(&["test", "--workspace"]),
            });
        }
        commands.queue(PushPassthroughStep {
            owner: row.entity,
            name: "Bundle release artifact",
            work: BundleStep {
                platform,
                debug: false,
            },
        });
        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_test(
    operations: Query<PlanRow, PlanFilter>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let mut forwarded = row
            .invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.test")) {
            continue;
        }

        commands.queue(PushRequest {
            owner: row.entity,
            name: "Acquire target lock",
            passthrough: false,
            request: debug::Acquire { inherit: true },
        });
        commands.queue(PushStep::from((row.entity, "Seed target cache", SeedStep)));
        let mut args = vec!["test".into(), "--workspace".into()];
        if let Ok(config) = configs.get(row.entity) {
            for excluded in &config.lint.test_exclude {
                args.extend(["--exclude".into(), excluded.into()]);
            }
        }
        if profile != "dev" {
            args.push("--release".into());
        }
        if let Some(features) = CliArgOsValue::from((row.invocation, "features")).0 {
            args.extend(["--features".into(), features.to_owned()]);
        }
        args.append(&mut forwarded);
        commands.queue(PushRequest {
            owner: row.entity,
            name: "Run Cargo",
            passthrough: true,
            request: cargo::Run { arguments: args },
        });

        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_lint(
    operations: Query<PlanRow, PlanFilter>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let mut forwarded = row
            .invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.lint")) {
            continue;
        }

        commands.queue(PushRequest {
            owner: row.entity,
            name: "Acquire target lock",
            passthrough: false,
            request: debug::Acquire { inherit: true },
        });
        commands.queue(PushStep::from((row.entity, "Seed target cache", SeedStep)));
        commands.queue(PushRequest {
            owner: row.entity,
            name: "Check formatting",
            passthrough: true,
            request: cargo::Run::from(&["fmt", "--all", "--", "--check"]),
        });
        let mut args = vec![
            "clippy".into(),
            "--workspace".into(),
            "--all-targets".into(),
        ];
        if profile != "dev" {
            args.push("--release".into());
        }
        if let Some(features) = CliArgOsValue::from((row.invocation, "features")).0 {
            args.extend(["--features".into(), features.to_owned()]);
        }
        args.append(&mut forwarded);
        let compiler_arguments = args[1..].to_vec();
        args.extend(["--".into(), "-D".into(), "warnings".into()]);
        commands.queue(PushRequest {
            owner: row.entity,
            name: "Run Clippy",
            passthrough: true,
            request: cargo::Run { arguments: args },
        });

        if configs
            .get(row.entity)
            .is_ok_and(|config| config.lint.dylint_path.is_some())
        {
            commands.queue(PushPassthroughStep {
                owner: row.entity,
                name: "Run compiler ownership lints",
                work: CompilerLintStep {
                    fixtures: false,
                    arguments: Some(compiler_arguments),
                },
            });
        }

        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_doctor(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.doctor")) {
            continue;
        }
        commands.queue(PushPassthroughStep {
            owner: row.entity,
            name: "Inspect tools",
            work: DoctorStep,
        });
        commands.entity(row.entity).insert(Planned);
    }
}

fn plan_setup(
    operations: Query<PlanRow, PlanFilter>,
    onboarding: Query<&SetupOnboarding>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let entity = row.entity;
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none() && (row.invocation.command == "dx.setup")) {
            continue;
        }
        let config = configs.get(entity).cloned().unwrap_or_default();

        if platform == "desktop" {
            commands.queue(PushStep::from((
                entity,
                "Check build storage",
                StorageCheckStep,
            )));
            commands.queue(PushRequest {
                owner: entity,
                name: "Acquire target lock",
                passthrough: false,
                request: debug::Acquire { inherit: true },
            });
            commands.queue(PushStep::from((
                entity,
                "Prepare native tools",
                NativeToolsStep,
            )));
            commands.queue(PushStep::from((
                entity,
                "Prepare stylesheet compiler",
                TailwindStep,
            )));
            if bool::from(&config.targets) {
                commands.queue(PushStep::from((
                    entity,
                    "Prepare packaging tools",
                    PackageToolsStep,
                )));
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Prepare signing identity",
                    passthrough: false,
                    request: debug::ResolveIdentity { print: false },
                });
            }
            if config
                .packaging
                .as_ref()
                .and_then(|pkg| pkg.cef.as_ref())
                .is_some()
            {
                commands.queue(PushStep::from((entity, "Prepare CEF helper", HelperStep)));
            }
        } else {
            commands.queue(PushStep::from((
                entity,
                "Prepare Dioxus tools",
                DioxusStep(platform.into()),
            )));
            if platform == "web" {
                commands.queue(PushStep::from((
                    entity,
                    "Prepare wasm optimizer",
                    BinaryenStep,
                )));
                commands.queue(PushStep::from((
                    entity,
                    "Prepare stylesheet compiler",
                    TailwindStep,
                )));
            }
        }

        if let Ok(state) = onboarding.get(entity)
            && state.interactive
        {
            commands.queue(PushStep::from((
                entity,
                "Install Git pre-push hook",
                SetupHooksStep,
            )));
            commands.queue(PushPassthroughStep {
                owner: entity,
                name: "Verify development environment",
                work: SetupHealthStep {
                    platform: platform.into(),
                    profile: profile.into(),
                    worktree: state.worktree.clone(),
                    branch: state.branch.clone(),
                    switched_worktree: state.switched_worktree,
                },
            });
        }

        commands.entity(entity).insert(Planned);
    }
}
