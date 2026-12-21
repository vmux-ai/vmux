use super::NativeReady;
use super::NativeRunner;
use crate::ExecutionSet;
use crate::native::Native;
use crate::native::cache::TargetSeeder;
use crate::native::cef::CefHelper;
use crate::native::dependencies::{
    DioxusInstaller, NativeDependencies, TailwindInstaller, ToolProbe,
};
use crate::native::ios::IosRelease;
use crate::native::ios::resources::IosResources;
use crate::native::tailwind::NativeTailwind;
use crate::steps::AutoTailwindStep;
use crate::steps::BinaryenStep;
use crate::steps::ConfiguredToolPath;
use crate::steps::DioxusStep;
use crate::steps::HelperStep;
use crate::steps::NativeToolsStep;
use crate::steps::PackageToolsStep;
use crate::steps::ProducedArtifacts;
use crate::steps::ReleaseIosStep;
use crate::steps::ResourcesIosStep;
use crate::steps::SeedStep;
use crate::steps::TailwindStep;
use crate::tailwind::TailwindPlan;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;

pub(super) struct SetupPlugin;

impl bevy_app::Plugin for SetupPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                run_seed,
                run_native_tools,
                run_helper,
                run_package_tools,
                run_dioxus,
                run_binaryen,
                run_tailwind,
                run_auto_tailwind,
                run_resources_ios,
                run_release_ios,
            )
                .in_set(ExecutionSet::RunNative),
        );
    }
}

fn run_seed(steps: NativeReady<SeedStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Seed target cache",
            |checkout, env, _, _, _| TargetSeeder(Native::new(checkout, env)).seed(),
        ) {
            break;
        }
    }
}

fn run_native_tools(steps: NativeReady<NativeToolsStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare native tools",
            |checkout, env, _, _, _| NativeDependencies(Native::new(checkout, env)).ensure_native(),
        ) {
            break;
        }
    }
}

fn run_helper(steps: NativeReady<HelperStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare CEF helper",
            |checkout, env, _, _, _| CefHelper(Native::new(checkout, env)).install(),
        ) {
            break;
        }
    }
}

fn run_package_tools(steps: NativeReady<PackageToolsStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare packaging tools",
            |checkout, env, _, _, _| NativeDependencies(Native::new(checkout, env)).package_tools(),
        ) {
            break;
        }
    }
}

fn run_dioxus(steps: NativeReady<DioxusStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let platform = step.0.clone();
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare Dioxus tools",
            move |checkout, env, tool_paths, _, entity| {
                let native = Native::new(checkout, env);
                DioxusInstaller(native.clone()).dioxus(&platform)?;
                let _ = tool_paths.send((
                    entity,
                    ConfiguredToolPath {
                        key: "DX_BIN",
                        path: ToolProbe(native).tool_path("DX_BIN", "dx"),
                    },
                ));
                Ok(())
            },
        ) {
            break;
        }
    }
}

fn run_binaryen(steps: NativeReady<BinaryenStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare wasm optimizer",
            |checkout, env, _, _, _| NativeDependencies(Native::new(checkout, env)).binaryen(),
        ) {
            break;
        }
    }
}

fn run_tailwind(steps: NativeReady<TailwindStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Prepare stylesheet compiler",
            |checkout, env, tool_paths, _, entity| {
                let native = Native::new(checkout, env);
                TailwindInstaller(native.clone()).install()?;
                let _ = tool_paths.send((
                    entity,
                    ConfiguredToolPath {
                        key: "TAILWINDCSS_BIN",
                        path: ToolProbe(native).tool_path("TAILWINDCSS_BIN", "tailwindcss"),
                    },
                ));
                Ok(())
            },
        ) {
            break;
        }
    }
}

fn run_auto_tailwind(steps: NativeReady<AutoTailwindStep>, mut runner: NativeRunner) {
    for (entity, step, parent, attempt, captured, checkout, settings) in &steps {
        let platform = step.platform.clone();
        let minify = step.minify;
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Build Tailwind stylesheet",
            move |checkout, env, tool_paths, _, entity| {
                let plans = TailwindPlan::detect_workspace(&checkout.root, &platform, minify);
                if plans.is_empty() {
                    return Ok(());
                }
                let tailwind = NativeTailwind(Native::new(checkout, env));
                let mut resolved = None;
                for plan in &plans {
                    if let Some(path) = tailwind.compile(plan)? {
                        resolved = Some(path);
                    }
                }
                if let Some(path) = resolved {
                    let _ = tool_paths.send((
                        entity,
                        ConfiguredToolPath {
                            key: "TAILWINDCSS_BIN",
                            path,
                        },
                    ));
                }
                Ok(())
            },
        ) {
            break;
        }
    }
}

fn run_resources_ios(steps: NativeReady<ResourcesIosStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Inject iOS resources",
            |checkout, env, _, _, _| IosResources(Native::new(checkout, env)).apply(),
        ) {
            break;
        }
    }
}

fn run_release_ios(steps: NativeReady<ReleaseIosStep>, mut runner: NativeRunner) {
    for (entity, _, parent, attempt, captured, checkout, settings) in &steps {
        if runner.spawn(
            entity,
            parent,
            attempt,
            captured,
            checkout,
            settings,
            "Sign and package iOS",
            |checkout, env, _, artifacts, entity| {
                IosRelease(Native::new(checkout, env)).release()?;
                let config = crate::project_config::DxProjectConfig::load(&checkout.root)
                    .unwrap_or_default();
                let mobile_pkg = config
                    .targets
                    .mobile
                    .as_ref()
                    .map(|mobile| mobile.package.as_str())
                    .unwrap_or(config.project.name.as_str());
                let mobile_bundle = config
                    .targets
                    .mobile
                    .as_ref()
                    .and_then(|mobile| mobile.bundle_name.as_deref())
                    .unwrap_or("Mobile.app");
                let _ = artifacts.send((
                    entity,
                    ProducedArtifacts(vec![
                        checkout
                            .target
                            .join("dx")
                            .join(mobile_pkg)
                            .join("release/ios")
                            .join(mobile_bundle),
                    ]),
                ));
                Ok(())
            },
        ) {
            break;
        }
    }
}
