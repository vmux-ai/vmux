use super::Planned;
use super::Planning;
use super::Plans;
use super::RouteStep;
use crate::cargo;
use crate::compiler_lint;
use crate::debug;
use crate::project_config::DxProjectConfig;
use crate::repository::Checkout;
use crate::serve::ServePlan;
use crate::setup::SetupOnboarding;
use crate::steps::AutoTailwindStep;
use crate::steps::BinaryenStep;
use crate::steps::BundleStep;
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
use vmux_ecs::cli::CliResult;

pub(super) struct WorkflowsPlugin;

impl bevy_app::Plugin for WorkflowsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                plan_run,
                plan_stop,
                plan_reset_layout,
                plan_test,
                plan_lint,
                plan_release,
                plan_doctor,
                plan_setup,
            )
                .chain()
                .in_set(RouteStep::Workflows),
        );
    }
}

fn plan_run(mut operations: Planning, checkouts: Query<&Checkout>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let website_serve = checkouts
            .get(entity)
            .is_ok_and(|checkout| ServePlan::is_monorepo_website_serve(invocation, &checkout.root));
        let profile = if website_serve {
            "dev"
        } else {
            vmux_ecs::cli::CliInvocationOps(invocation)
                .value("build-profile")
                .unwrap_or("dev")
        };
        let platform = if website_serve {
            "web"
        } else {
            vmux_ecs::cli::CliInvocationOps(invocation)
                .value("platform")
                .unwrap_or("desktop")
        };
        if !(dispatch.is_none()
            && !auto_build
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.run") || website_serve))
        {
            continue;
        }
        let no_build = vmux_ecs::cli::CliInvocationOps(invocation).flag("no-build");
        if platform != "desktop" && no_build {
            plans.commands.entity(entity).insert((
                OperationState::Failed,
                CliResult(Err(format!(
                    "--no-build is only supported for desktop runs, not {platform}"
                ))),
            ));
            continue;
        }

        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        if platform != "desktop" {
            plans.step(
                entity,
                &mut tail,
                "Prepare Dioxus tools",
                DioxusStep(platform.into()),
            );
            if platform == "web" {
                plans.step(entity, &mut tail, "Prepare wasm optimizer", BinaryenStep);
                plans.step(
                    entity,
                    &mut tail,
                    "Prepare stylesheet compiler",
                    TailwindStep,
                );
                plans.step(entity, &mut tail, "Build stylesheet", CssStep);
            }
            if platform == "ios" {
                plans.step(entity, &mut tail, "Prepare simulator", SimulatorStep);
            }
            if platform == "ios" || platform == "android" {
                plans.step(
                    entity,
                    &mut tail,
                    "Build Tailwind stylesheet",
                    AutoTailwindStep {
                        platform: platform.into(),
                        minify: profile != "dev",
                    },
                );
            }
        }
        if platform == "desktop" {
            plans.request(
                entity,
                &mut tail,
                "Launch desktop app",
                debug::Run {
                    profile: profile.into(),
                    platform: platform.into(),
                    allow_build: !no_build,
                },
            );
        } else {
            plans.passthrough_request(
                entity,
                &mut tail,
                "Run artifact",
                debug::Run {
                    profile: profile.into(),
                    platform: platform.into(),
                    allow_build: false,
                },
            );
        }

        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_stop(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.stop")) {
            continue;
        }
        plans.request(entity, &mut tail, "Stop development service", debug::Stop);
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_reset_layout(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none()
            && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.reset-layout"))
        {
            continue;
        }
        plans.step(entity, &mut tail, "Reset layout files", ResetLayoutStep);
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_release(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let is_release = vmux_ecs::cli::CliInvocationOps(invocation).is("dx.release")
            || vmux_ecs::cli::CliInvocationOps(invocation).is("dx.checks.release");
        if !(dispatch.is_none() && is_release) {
            continue;
        }
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .map(str::to_owned);
        let skip_checks = vmux_ecs::cli::CliInvocationOps(invocation).flag("skip-checks");
        if !skip_checks {
            plans.request(
                entity,
                &mut tail,
                "Acquire target lock",
                debug::Acquire { inherit: true },
            );
            plans.step(entity, &mut tail, "Seed target cache", SeedStep);
            plans.passthrough_request(
                entity,
                &mut tail,
                "Check formatting",
                cargo::Run::new(&["fmt", "--all", "--", "--check"]),
            );
            plans.passthrough_request(
                entity,
                &mut tail,
                "Run workspace tests",
                cargo::Run::new(&["test", "--workspace"]),
            );
        }
        plans.passthrough_step(
            entity,
            &mut tail,
            "Bundle release artifact",
            BundleStep {
                platform,
                debug: false,
            },
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_test(mut operations: Planning, configs: Query<&DxProjectConfig>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.test")) {
            continue;
        }

        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        plans.step(entity, &mut tail, "Seed target cache", SeedStep);
        let mut args = vec!["test".into(), "--workspace".into()];
        if let Ok(config) = configs.get(entity) {
            for excluded in &config.lint.test_exclude {
                args.extend(["--exclude".into(), excluded.into()]);
            }
        }
        if profile != "dev" {
            args.push("--release".into());
        }
        if let Some(features) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("features") {
            args.extend(["--features".into(), features.to_owned()]);
        }
        args.append(&mut forwarded);
        plans.passthrough_request(
            entity,
            &mut tail,
            "Run Cargo",
            cargo::Run { arguments: args },
        );

        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_lint(mut operations: Planning, configs: Query<&DxProjectConfig>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.lint")) {
            continue;
        }

        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        plans.step(entity, &mut tail, "Seed target cache", SeedStep);
        plans.passthrough_request(
            entity,
            &mut tail,
            "Check formatting",
            cargo::Run::new(&["fmt", "--all", "--", "--check"]),
        );
        let mut args = vec![
            "clippy".into(),
            "--workspace".into(),
            "--all-targets".into(),
        ];
        if profile != "dev" {
            args.push("--release".into());
        }
        if let Some(features) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("features") {
            args.extend(["--features".into(), features.to_owned()]);
        }
        args.append(&mut forwarded);
        let compiler_arguments = args[1..].to_vec();
        args.extend(["--".into(), "-D".into(), "warnings".into()]);
        plans.passthrough_request(
            entity,
            &mut tail,
            "Run Clippy",
            cargo::Run { arguments: args },
        );

        if configs
            .get(entity)
            .is_ok_and(|config| config.lint.dylint_path.is_some())
        {
            plans.passthrough_request(
                entity,
                &mut tail,
                "Run compiler ownership lints",
                compiler_lint::Run {
                    fixtures: false,
                    arguments: Some(compiler_arguments),
                },
            );
        }

        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_doctor(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.doctor")) {
            continue;
        }
        plans.passthrough_step(entity, &mut tail, "Inspect tools", DoctorStep);
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_setup(
    mut operations: Planning,
    onboarding: Query<&SetupOnboarding>,
    configs: Query<&DxProjectConfig>,
    mut plans: Plans,
) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.setup")) {
            continue;
        }
        let config = configs.get(entity).cloned().unwrap_or_default();

        if platform == "desktop" {
            plans.step(entity, &mut tail, "Check build storage", StorageCheckStep);
            plans.request(
                entity,
                &mut tail,
                "Acquire target lock",
                debug::Acquire { inherit: true },
            );
            plans.step(entity, &mut tail, "Prepare native tools", NativeToolsStep);
            plans.step(
                entity,
                &mut tail,
                "Prepare stylesheet compiler",
                TailwindStep,
            );
            if crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle() {
                plans.step(
                    entity,
                    &mut tail,
                    "Prepare packaging tools",
                    PackageToolsStep,
                );
                plans.request(
                    entity,
                    &mut tail,
                    "Prepare signing identity",
                    debug::IdentityRequest { print: false },
                );
            }
            if crate::project_config::DxProjectConfigOps(&config)
                .cef()
                .is_some()
            {
                plans.step(entity, &mut tail, "Prepare CEF helper", HelperStep);
            }
        } else {
            plans.step(
                entity,
                &mut tail,
                "Prepare Dioxus tools",
                DioxusStep(platform.into()),
            );
            if platform == "web" {
                plans.step(entity, &mut tail, "Prepare wasm optimizer", BinaryenStep);
                plans.step(
                    entity,
                    &mut tail,
                    "Prepare stylesheet compiler",
                    TailwindStep,
                );
            }
        }

        if let Ok(state) = onboarding.get(entity)
            && state.interactive
        {
            plans.step(
                entity,
                &mut tail,
                "Install Git pre-push hook",
                SetupHooksStep,
            );
            plans.passthrough_step(
                entity,
                &mut tail,
                "Verify development environment",
                SetupHealthStep {
                    platform: platform.into(),
                    profile: profile.into(),
                    worktree: state.worktree.clone(),
                    branch: state.branch.clone(),
                    switched_worktree: state.switched_worktree,
                },
            );
        }

        plans.commands.entity(entity).insert(Planned);
    }
}
