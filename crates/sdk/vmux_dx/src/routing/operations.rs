use super::Planned;
use super::Planning;
use super::Plans;
use super::RouteStep;
use crate::cargo;
use crate::compiler_lint;
use crate::debug;
#[cfg(not(feature = "demo"))]
use crate::demo::DemoDelegateStep;
#[cfg(feature = "demo")]
use crate::demo::{DemoRecordStep, StudioScreenshotStep};
use crate::repository::Checkout;
use crate::serve::ServePlan;
use crate::steps::BundleStep;
use crate::steps::CliCompileStep;
use crate::steps::CliPackageStep;
use crate::steps::ConsumerStep;
use crate::steps::ExampleStep;
use crate::steps::InternalStep;
use crate::steps::NativeInputsStep;
use crate::steps::ScopeStep;
use crate::steps::SeedStep;
use crate::steps::ServeStep;
use crate::steps::StorageCheckStep;
use crate::steps::StorageCleanStep;
use crate::steps::StorageFinishStep;
use crate::steps::StoragePreflightStep;
use crate::steps::StorageStatusStep;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliResult;

pub(super) struct OperationsPlugin;

impl bevy_app::Plugin for OperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                plan_cache_status,
                plan_cache_clean,
                plan_ci_scope,
                plan_ci_native,
                plan_example,
                plan_serve,
                plan_bundle,
                plan_checks,
                plan_sdk,
                plan_screenshot,
                plan_demo,
                plan_cli_release,
                plan_internal,
                refuse_plan,
            )
                .chain()
                .in_set(RouteStep::Operations),
        );
    }
}

fn plan_cache_status(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none()
            && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.cache.status"))
        {
            continue;
        }
        plans.step(entity, &mut tail, "Report build storage", StorageStatusStep);
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_cache_clean(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.cache.clean"))
        {
            continue;
        }

        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        plans.step(
            entity,
            &mut tail,
            "Clean build cache",
            StorageCleanStep {
                apply: vmux_ecs::cli::CliInvocationOps(invocation).flag("apply"),
                allowed_targets: None,
            },
        );

        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_ci_scope(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.ci-scope")) {
            continue;
        }
        plans.step(entity, &mut tail, "Select CI scope", ScopeStep(forwarded));
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_ci_native(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.ci-native")) {
            continue;
        }
        plans.step(
            entity,
            &mut tail,
            "Classify native CI inputs",
            NativeInputsStep(forwarded),
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_example(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.example")) {
            continue;
        }
        let name = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("name")
            .map(str::to_owned);
        let list = vmux_ecs::cli::CliInvocationOps(invocation).flag("list");
        let headless = vmux_ecs::cli::CliInvocationOps(invocation).flag("headless");
        let forward = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        plans.passthrough_step(
            entity,
            &mut tail,
            "Run example",
            ExampleStep {
                name,
                list,
                headless,
                forward,
            },
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_serve(mut operations: Planning, checkouts: Query<&Checkout>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.serve")) {
            continue;
        }
        if checkouts
            .get(entity)
            .is_ok_and(|checkout| ServePlan::is_monorepo_website_serve(invocation, &checkout.root))
        {
            continue;
        }
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .map(str::to_owned);
        let release = vmux_ecs::cli::CliInvocationOps(invocation).flag("release");
        let forward = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        plans.passthrough_step(
            entity,
            &mut tail,
            "Serve app",
            ServeStep {
                platform,
                release,
                forward,
            },
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_bundle(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.bundle")) {
            continue;
        }
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .map(str::to_owned);
        let debug = vmux_ecs::cli::CliInvocationOps(invocation).flag("debug");
        plans.passthrough_step(
            entity,
            &mut tail,
            "Bundle app",
            BundleStep { platform, debug },
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_checks(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.checks.test"))
        {
            continue;
        }
        plans.step(
            entity,
            &mut tail,
            "Run external integration",
            InternalStep {
                task: "pre-push".into(),
                arguments: Vec::new(),
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Check compiler lint fixtures and source",
            compiler_lint::Run {
                fixtures: true,
                arguments: Some(Vec::new()),
            },
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_sdk(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.checks.sdk"))
        {
            continue;
        }
        let mut arguments = Vec::new();
        for flag in ["host", "git", "publish"] {
            if vmux_ecs::cli::CliInvocationOps(invocation).flag(flag) {
                arguments.push(format!("--{flag}").into());
            }
        }
        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        plans.step(
            entity,
            &mut tail,
            "Validate public SDK",
            ConsumerStep(arguments),
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_screenshot(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none()
            && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.checks.screenshot"))
        {
            continue;
        }
        #[cfg(feature = "demo")]
        {
            let plan = match vmux_demo::StudioScreenshotPlan::try_from(invocation) {
                Ok(plan) => plan,
                Err(error) => {
                    plans
                        .commands
                        .entity(entity)
                        .insert((OperationState::Failed, CliResult(Err(error.to_string()))));
                    continue;
                }
            };
            plans.passthrough_step(
                entity,
                &mut tail,
                "Capture studio screenshot",
                StudioScreenshotStep(plan),
            );
        }
        #[cfg(not(feature = "demo"))]
        {
            plans.passthrough_step(
                entity,
                &mut tail,
                "Capture studio screenshot",
                DemoDelegateStep,
            );
        }
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_demo(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.checks.demo"))
        {
            continue;
        }
        #[cfg(feature = "demo")]
        {
            let step = DemoRecordStep(vmux_demo::DemoOptions::from(invocation));
            plans.passthrough_step(
                entity,
                &mut tail,
                "Run declarative website demo pipeline",
                step,
            );
        }
        #[cfg(not(feature = "demo"))]
        {
            plans.passthrough_step(
                entity,
                &mut tail,
                "Run declarative website demo pipeline",
                DemoDelegateStep,
            );
        }
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_cli_release(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        if !(dispatch.is_none()
            && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.internal")
            && vmux_ecs::cli::CliInvocationOps(invocation).value("task") == Some("cli-release"))
        {
            continue;
        }
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        let preview = match forwarded.as_slice() {
            [] => false,
            [value] if value == "preview" => true,
            _ => {
                plans.commands.entity(entity).insert((
                    OperationState::Failed,
                    CliResult(Err(
                        "cli-release accepts only an optional preview channel".into()
                    )),
                ));
                continue;
            }
        };
        plans.step(entity, &mut tail, "Check build storage", StorageCheckStep);
        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: true },
        );
        plans.step(
            entity,
            &mut tail,
            "Check build storage",
            StoragePreflightStep,
        );
        plans.step(
            entity,
            &mut tail,
            "Build standalone release CLI",
            CliCompileStep,
        );
        plans.step(
            entity,
            &mut tail,
            "Verify and package standalone release CLI",
            CliPackageStep(preview),
        );
        plans.step(
            entity,
            &mut tail,
            "Finish build storage",
            StorageFinishStep("release".into()),
        );
        plans.commands.entity(entity).insert(Planned);
    }
}

fn plan_internal(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, _auto_build, mut tail) in &mut operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && vmux_ecs::cli::CliInvocationOps(invocation).is("dx.internal")) {
            continue;
        }
        let Some(task) = vmux_ecs::cli::CliInvocationOps(invocation).value("task") else {
            plans.commands.entity(entity).insert((
                OperationState::Failed,
                CliResult(Err("Missing integration task".into())),
            ));
            continue;
        };
        if task == "cli-release" {
            continue;
        }
        if task == "cargo" {
            plans.request(
                entity,
                &mut tail,
                "Acquire target lock",
                debug::Acquire { inherit: true },
            );
            plans.step(entity, &mut tail, "Seed target cache", SeedStep);
        }
        match task {
            "ecs-lint" => {
                let test = forwarded.as_slice() == [OsString::from("--test")];
                plans.request(
                    entity,
                    &mut tail,
                    "Run compiler ownership lints",
                    compiler_lint::Run {
                        fixtures: test,
                        arguments: if test { None } else { Some(forwarded) },
                    },
                );
            }
            "cargo" => {
                plans.request(
                    entity,
                    &mut tail,
                    "Run Cargo",
                    cargo::Run {
                        arguments: forwarded,
                    },
                );
            }
            "ensure-signing" => {
                plans.request(
                    entity,
                    &mut tail,
                    "Prepare signing identity",
                    debug::IdentityRequest { print: true },
                );
            }
            "debug-sign" => {
                plans.request(entity, &mut tail, "Sign debug binaries", debug::Sign);
            }
            "debug-bundle" => {
                plans.request(entity, &mut tail, "Bundle debug app", debug::Bundle);
            }
            _ => {
                plans.step(
                    entity,
                    &mut tail,
                    "Run external integration",
                    InternalStep {
                        task: task.into(),
                        arguments: forwarded,
                    },
                );
            }
        }
        plans.commands.entity(entity).insert(Planned);
    }
}

fn refuse_plan(operations: Planning, mut commands: Commands) {
    for (entity, _, dispatch, _, _, _) in &operations {
        let error = if dispatch.is_some() {
            "Workspace provider is unavailable"
        } else {
            "Unknown development command"
        };
        commands
            .entity(entity)
            .insert((OperationState::Failed, CliResult(Err(error.into()))));
    }
}
