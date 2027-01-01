use std::ffi::{OsStr, OsString};

use super::NativeRunner;
use super::NativeStep;
use super::ReadyNativeStep;
use crate::ExecutionSet;
use crate::environment::EnvVar;
use crate::native::Native;
use crate::native::cache::TargetSeeder;
use crate::native::cef::CefHelper;
use crate::native::dependencies::{
    DioxusInstaller, EnsuredNativeTools, InstalledBinaryen, InstalledPackageTools,
    TailwindInstaller,
};
use crate::native::ios::PackagedIosRelease;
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

fn run_seed(steps: Query<NativeStep, (With<SeedStep>, ReadyNativeStep)>, mut runner: NativeRunner) {
    for target in &steps {
        if runner.spawn(&target, "Seed target cache", |checkout, env, _, _, _| {
            TargetSeeder::try_from(&Native::from((checkout, env))).map(|_| ())
        }) {
            break;
        }
    }
}

fn run_native_tools(
    steps: Query<NativeStep, (With<NativeToolsStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Prepare native tools", |checkout, env, _, _, _| {
            EnsuredNativeTools::try_from(&Native::from((checkout, env))).map(|_| ())
        }) {
            break;
        }
    }
}

fn run_helper(
    steps: Query<NativeStep, (With<HelperStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Prepare CEF helper", |checkout, env, _, _, _| {
            CefHelper::try_from(&Native::from((checkout, env))).map(|_| ())
        }) {
            break;
        }
    }
}

fn run_package_tools(
    steps: Query<NativeStep, (With<PackageToolsStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(
            &target,
            "Prepare packaging tools",
            |checkout, env, _, _, _| {
                InstalledPackageTools::try_from(&Native::from((checkout, env))).map(|_| ())
            },
        ) {
            break;
        }
    }
}

fn run_dioxus(steps: Query<(&DioxusStep, NativeStep), ReadyNativeStep>, mut runner: NativeRunner) {
    for (step, target) in &steps {
        let platform = step.0.clone();
        if runner.spawn(
            &target,
            "Prepare Dioxus tools",
            move |checkout, env, tool_paths, _, entity| {
                let native = Native::from((checkout, env));
                DioxusInstaller::try_from((&native, platform.as_str()))?;
                let _ = tool_paths.send((
                    entity,
                    ConfiguredToolPath {
                        key: "DX_BIN",
                        path: EnvVar::from((
                            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                            "DX_BIN",
                        ))
                        .0
                        .map(OsStr::to_os_string)
                        .unwrap_or_else(|| OsString::from("dx")),
                    },
                ));
                Ok(())
            },
        ) {
            break;
        }
    }
}

fn run_binaryen(
    steps: Query<NativeStep, (With<BinaryenStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(
            &target,
            "Prepare wasm optimizer",
            |checkout, env, _, _, _| {
                InstalledBinaryen::try_from(&Native::from((checkout, env))).map(|_| ())
            },
        ) {
            break;
        }
    }
}

fn run_tailwind(
    steps: Query<NativeStep, (With<TailwindStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(
            &target,
            "Prepare stylesheet compiler",
            |checkout, env, tool_paths, _, entity| {
                let native = Native::from((checkout, env));
                TailwindInstaller::try_from(&native)?;
                let _ = tool_paths.send((
                    entity,
                    ConfiguredToolPath {
                        key: "TAILWINDCSS_BIN",
                        path: EnvVar::from((
                            &*(native.environment.lock().unwrap_or_else(|p| p.into_inner())),
                            "TAILWINDCSS_BIN",
                        ))
                        .0
                        .map(OsStr::to_os_string)
                        .unwrap_or_else(|| OsString::from("tailwindcss")),
                    },
                ));
                Ok(())
            },
        ) {
            break;
        }
    }
}

fn run_auto_tailwind(
    steps: Query<(&AutoTailwindStep, NativeStep), ReadyNativeStep>,
    mut runner: NativeRunner,
) {
    for (step, target) in &steps {
        let platform = step.platform.clone();
        let minify = step.minify;
        if runner.spawn(
            &target,
            "Build Tailwind stylesheet",
            move |checkout, env, tool_paths, _, entity| {
                let mut plans = Vec::new();
                if let Ok(config) = crate::project_config::DxProjectConfig::try_from(&checkout.root)
                    && !config.assets.tailwind.is_empty()
                {
                    for entry in &config.assets.tailwind {
                        if entry
                            .platform
                            .as_deref()
                            .is_some_and(|configured| configured != platform)
                        {
                            continue;
                        }
                        let directory = match entry.dir.as_deref() {
                            Some(".") | None => checkout.root.clone(),
                            Some(rel) => checkout.root.join(rel),
                        };
                        if let (Some(input), Some(output)) =
                            (entry.input.as_deref(), entry.output.as_deref())
                        {
                            let input_path = directory.join(input);
                            if crate::fs_jobs::ReadSymlinkMetadata::try_from(input_path.clone())
                                .is_ok_and(|metadata| {
                                    metadata.0.is_file() && !metadata.0.file_type().is_symlink()
                                })
                            {
                                plans.push(TailwindPlan {
                                    target: crate::tailwind::TailwindTarget {
                                        root: directory.clone(),
                                        input: input_path,
                                        output: directory.join(output),
                                        config: None,
                                    },
                                    minify,
                                });
                            }
                        } else if let Ok(plan) = TailwindPlan::try_from((&directory, minify)) {
                            plans.push(plan);
                        }
                    }
                } else if let Ok(plan) = TailwindPlan::try_from((&checkout.root, minify)) {
                    plans.push(plan);
                }
                if plans.is_empty() {
                    return Ok(());
                }
                let native = Native::from((checkout, env));
                let mut resolved = None;
                for plan in &plans {
                    NativeTailwind::try_from((&native, plan))?;
                    if !crate::native::NativeEnvPresent::from((&native, "VMUX_SKIP_DX_BUILD")).0 {
                        resolved = Option::<OsString>::from(&NativeTailwind(native.clone()));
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

fn run_resources_ios(
    steps: Query<NativeStep, (With<ResourcesIosStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(&target, "Inject iOS resources", |checkout, env, _, _, _| {
            IosResources::try_from(&Native::from((checkout, env))).map(|_| ())
        }) {
            break;
        }
    }
}

fn run_release_ios(
    steps: Query<NativeStep, (With<ReleaseIosStep>, ReadyNativeStep)>,
    mut runner: NativeRunner,
) {
    for target in &steps {
        if runner.spawn(
            &target,
            "Sign and package iOS",
            |checkout, env, _, artifacts, entity| {
                PackagedIosRelease::try_from(&Native::from((checkout, env)))?;
                let config = crate::project_config::DxProjectConfig::try_from(&checkout.root)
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
