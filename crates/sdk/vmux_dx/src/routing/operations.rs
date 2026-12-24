use super::PlanFilter;
use super::PlanRow;
use super::Planned;
use super::PushPassthroughStep;
use super::PushRequest;
use super::PushStep;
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

fn plan_cache_status(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.cache.status")) {
            continue;
        }
        commands.queue(PushStep::from((
            entity,
            "Report build storage",
            StorageStatusStep,
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn plan_cache_clean(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.cache.clean")) {
            continue;
        }

        commands.queue(PushRequest {
            owner: entity,
            name: "Acquire target lock",
            passthrough: false,
            request: debug::Acquire { inherit: true },
        });
        commands.queue(PushStep::from((
            entity,
            "Clean build cache",
            StorageCleanStep {
                apply: vmux_ecs::cli::CliFlag::from((invocation, "apply")).0,
                allowed_targets: None,
            },
        )));

        commands.entity(entity).insert(Planned);
    }
}

fn plan_ci_scope(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && (invocation.command == "dx.ci-scope")) {
            continue;
        }
        commands.queue(PushStep::from((
            entity,
            "Select CI scope",
            ScopeStep(forwarded),
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn plan_ci_native(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && (invocation.command == "dx.ci-native")) {
            continue;
        }
        commands.queue(PushStep::from((
            entity,
            "Classify native CI inputs",
            NativeInputsStep(forwarded),
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn plan_example(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.example")) {
            continue;
        }
        let name = vmux_ecs::cli::CliArgValue::from((invocation, "name"))
            .0
            .map(str::to_owned);
        let list = vmux_ecs::cli::CliFlag::from((invocation, "list")).0;
        let headless = vmux_ecs::cli::CliFlag::from((invocation, "headless")).0;
        let forward = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        commands.queue(PushPassthroughStep {
            owner: entity,
            name: "Run example",
            work: ExampleStep {
                name,
                list,
                headless,
                forward,
            },
        });
        commands.entity(entity).insert(Planned);
    }
}

fn plan_serve(
    operations: Query<PlanRow, PlanFilter>,
    checkouts: Query<&Checkout>,
    mut commands: Commands,
) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.serve")) {
            continue;
        }
        if checkouts
            .get(entity)
            .is_ok_and(|checkout| ServePlan::is_monorepo_website_serve(invocation, &checkout.root))
        {
            continue;
        }
        let platform = vmux_ecs::cli::CliArgValue::from((invocation, "platform"))
            .0
            .map(str::to_owned);
        let release = vmux_ecs::cli::CliFlag::from((invocation, "release")).0;
        let forward = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        commands.queue(PushPassthroughStep {
            owner: entity,
            name: "Serve app",
            work: ServeStep {
                platform,
                release,
                forward,
            },
        });
        commands.entity(entity).insert(Planned);
    }
}

fn plan_bundle(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.bundle")) {
            continue;
        }
        let platform = vmux_ecs::cli::CliArgValue::from((invocation, "platform"))
            .0
            .map(str::to_owned);
        let debug = vmux_ecs::cli::CliFlag::from((invocation, "debug")).0;
        commands.queue(PushPassthroughStep {
            owner: entity,
            name: "Bundle app",
            work: BundleStep { platform, debug },
        });
        commands.entity(entity).insert(Planned);
    }
}

fn plan_checks(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.checks.test")) {
            continue;
        }
        commands.queue(PushStep::from((
            entity,
            "Run external integration",
            InternalStep {
                task: "pre-push".into(),
                arguments: Vec::new(),
            },
        )));
        commands.queue(PushRequest {
            owner: entity,
            name: "Check compiler lint fixtures and source",
            passthrough: false,
            request: compiler_lint::Run {
                fixtures: true,
                arguments: Some(Vec::new()),
            },
        });
        commands.entity(entity).insert(Planned);
    }
}

fn plan_sdk(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.checks.sdk")) {
            continue;
        }
        let mut arguments = Vec::new();
        for flag in ["host", "git", "publish"] {
            if vmux_ecs::cli::CliFlag::from((invocation, flag)).0 {
                arguments.push(format!("--{flag}").into());
            }
        }
        commands.queue(PushRequest {
            owner: entity,
            name: "Acquire target lock",
            passthrough: false,
            request: debug::Acquire { inherit: true },
        });
        commands.queue(PushStep::from((
            entity,
            "Validate public SDK",
            ConsumerStep(arguments),
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn plan_screenshot(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.checks.screenshot")) {
            continue;
        }
        #[cfg(feature = "demo")]
        {
            let plan = match vmux_demo::StudioScreenshotPlan::try_from(invocation) {
                Ok(plan) => plan,
                Err(error) => {
                    commands
                        .entity(entity)
                        .insert((OperationState::Failed, CliResult(Err(error.to_string()))));
                    continue;
                }
            };
            commands.queue(PushPassthroughStep {
                owner: entity,
                name: "Capture studio screenshot",
                work: StudioScreenshotStep(plan),
            });
        }
        #[cfg(not(feature = "demo"))]
        {
            commands.queue(PushPassthroughStep {
                owner: entity,
                name: "Capture studio screenshot",
                work: DemoDelegateStep,
            });
        }
        commands.entity(entity).insert(Planned);
    }
}

fn plan_demo(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none() && (invocation.command == "dx.checks.demo")) {
            continue;
        }
        #[cfg(feature = "demo")]
        {
            let step = DemoRecordStep(vmux_demo::DemoOptions::from(invocation));
            commands.queue(PushPassthroughStep {
                owner: entity,
                name: "Run declarative website demo pipeline",
                work: step,
            });
        }
        #[cfg(not(feature = "demo"))]
        {
            commands.queue(PushPassthroughStep {
                owner: entity,
                name: "Run declarative website demo pipeline",
                work: DemoDelegateStep,
            });
        }
        commands.entity(entity).insert(Planned);
    }
}

fn plan_cli_release(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        if !(dispatch.is_none()
            && (invocation.command == "dx.internal")
            && vmux_ecs::cli::CliArgValue::from((invocation, "task")).0 == Some("cli-release"))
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
                commands.entity(entity).insert((
                    OperationState::Failed,
                    CliResult(Err(
                        "cli-release accepts only an optional preview channel".into()
                    )),
                ));
                continue;
            }
        };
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
            "Check build storage",
            StoragePreflightStep,
        )));
        commands.queue(PushStep::from((
            entity,
            "Build standalone release CLI",
            CliCompileStep,
        )));
        commands.queue(PushStep::from((
            entity,
            "Verify and package standalone release CLI",
            CliPackageStep(preview),
        )));
        commands.queue(PushStep::from((
            entity,
            "Finish build storage",
            StorageFinishStep("release".into()),
        )));
        commands.entity(entity).insert(Planned);
    }
}

fn plan_internal(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for (entity, invocation, dispatch, _storage, _auto_build, _tail) in &operations {
        let forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && (invocation.command == "dx.internal")) {
            continue;
        }
        let Some(task) = vmux_ecs::cli::CliArgValue::from((invocation, "task")).0 else {
            commands.entity(entity).insert((
                OperationState::Failed,
                CliResult(Err("Missing integration task".into())),
            ));
            continue;
        };
        if task == "cli-release" {
            continue;
        }
        if task == "cargo" {
            commands.queue(PushRequest {
                owner: entity,
                name: "Acquire target lock",
                passthrough: false,
                request: debug::Acquire { inherit: true },
            });
            commands.queue(PushStep::from((entity, "Seed target cache", SeedStep)));
        }
        match task {
            "ecs-lint" => {
                let test = forwarded.as_slice() == [OsString::from("--test")];
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Run compiler ownership lints",
                    passthrough: false,
                    request: compiler_lint::Run {
                        fixtures: test,
                        arguments: if test { None } else { Some(forwarded) },
                    },
                });
            }
            "cargo" => {
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Run Cargo",
                    passthrough: false,
                    request: cargo::Run {
                        arguments: forwarded,
                    },
                });
            }
            "ensure-signing" => {
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Prepare signing identity",
                    passthrough: false,
                    request: debug::IdentityRequest { print: true },
                });
            }
            "debug-sign" => {
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Sign debug binaries",
                    passthrough: false,
                    request: debug::Sign,
                });
            }
            "debug-bundle" => {
                commands.queue(PushRequest {
                    owner: entity,
                    name: "Bundle debug app",
                    passthrough: false,
                    request: debug::Bundle,
                });
            }
            _ => {
                commands.queue(PushStep::from((
                    entity,
                    "Run external integration",
                    InternalStep {
                        task: task.into(),
                        arguments: forwarded,
                    },
                )));
            }
        }
        commands.entity(entity).insert(Planned);
    }
}

fn refuse_plan(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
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
