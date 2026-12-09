use super::AutoBuild;
use super::Planned;
use super::Planning;
use super::Plans;
use super::RouteStep;
use crate::cargo;
use crate::debug;
use crate::project_config::DxProjectConfig;
use crate::steps::AutoTailwindStep;
use crate::steps::BinaryenStep;
use crate::steps::CssStep;
use crate::steps::DesktopPackageStep;
use crate::steps::DioxusStep;
use crate::steps::FlattenWebStep;
use crate::steps::NativeToolsStep;
use crate::steps::PackageToolsStep;
use crate::steps::ReleaseIosStep;
use crate::steps::ResourcesIosStep;
use crate::steps::SeedStep;
use crate::steps::StorageCheckStep;
use crate::steps::StorageFinishStep;
use crate::steps::StoragePreflightStep;
use crate::steps::TailwindStep;
use crate::steps::VerifyIosStep;
use crate::workspace;
use bevy_app::App;
use bevy_app::Update;
use bevy_ecs::prelude::*;
use std::ffi::OsString;
use vmux_ecs::OperationState;
use vmux_ecs::cli::CliResult;

pub(super) struct TargetsPlugin;

impl bevy_app::Plugin for TargetsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                plan_provider,
                prepare_build,
                plan_desktop_dev,
                plan_desktop_package,
                plan_mobile_release,
                plan_mobile,
                plan_web,
                refuse_build,
                finish_build_plan,
            )
                .chain()
                .in_set(RouteStep::Targets),
        );
    }
}

fn plan_provider(
    mut operations: Planning,
    providers: Query<&workspace::Provider>,
    mut plans: Plans,
) {
    for (entity, _invocation, dispatch, storage, _auto_build, mut tail) in &mut operations {
        if dispatch.is_none() {
            continue;
        }
        let dispatch = dispatch.unwrap();
        let Ok(provider) = providers.get(dispatch.provider) else {
            continue;
        };
        plans.request(
            entity,
            &mut tail,
            "Check available build space",
            debug::Capacity {
                minimum: storage.policy.minimum,
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Acquire target lock",
            debug::Acquire { inherit: false },
        );
        plans.request(
            entity,
            &mut tail,
            "Check available build space",
            debug::Capacity {
                minimum: storage.policy.minimum,
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Build workspace CLI provider",
            debug::Compile {
                package: provider.package.clone(),
                binary: provider.binary.clone(),
                manifest: provider.cargo.clone(),
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Publish workspace CLI executable snapshot",
            debug::Snapshot {
                binary: provider.binary.clone(),
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Run workspace CLI provider",
            debug::Invoke {
                arguments: dispatch.arguments.clone(),
            },
        );

        plans.commands.entity(entity).insert(Planned);
    }
}

fn prepare_build(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let fresh_build =
            vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") && tail.0.is_none();
        if !(dispatch.is_none() && (fresh_build || auto_build)) {
            continue;
        }
        plans.step(entity, &mut tail, "Check build storage", StorageCheckStep);
        if !auto_build {
            plans.request(
                entity,
                &mut tail,
                "Acquire target lock",
                debug::Acquire { inherit: true },
            );
        }
        plans.step(entity, &mut tail, "Seed target cache", SeedStep);
        plans.step(
            entity,
            &mut tail,
            "Check build storage",
            StoragePreflightStep,
        );
    }
}

fn plan_desktop_dev(mut operations: Planning, configs: Query<&DxProjectConfig>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && (platform == "desktop" && profile == "dev"))
        {
            continue;
        }
        let config = configs.get(entity).cloned().unwrap_or_default();
        if !crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle() {
            plans.step(
                entity,
                &mut tail,
                "Build Tailwind stylesheet",
                AutoTailwindStep {
                    platform: "desktop".into(),
                    minify: false,
                },
            );
            plans.request(entity, &mut tail, "Invalidate old artifact", debug::Clear);
            let mut args = vec![
                "build".into(),
                "-p".into(),
                crate::project_config::DxProjectConfigOps(&config)
                    .desktop_package()
                    .into(),
            ];
            if let Some(bin) = config
                .targets
                .desktop
                .as_ref()
                .and_then(|desktop| desktop.bin.as_deref())
            {
                args.extend(["--bin".into(), bin.into()]);
            }
            if let Some(features) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("features")
            {
                args.extend(["--features".into(), features.to_owned()]);
            }
            args.append(&mut forwarded);
            plans.request(
                entity,
                &mut tail,
                "Build desktop app",
                cargo::Run { arguments: args },
            );
            plans.request(
                entity,
                &mut tail,
                "Verify and publish debug artifact",
                debug::Publish,
            );
            continue;
        }
        plans.desktop_bundle_dev(entity, invocation, &config, &mut forwarded, &mut tail);
    }
}

fn plan_desktop_package(
    mut operations: Planning,
    configs: Query<&DxProjectConfig>,
    mut plans: Plans,
) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && (platform == "desktop" && profile != "dev"))
        {
            continue;
        }
        let config = configs.get(entity).cloned().unwrap_or_default();
        if !crate::project_config::DxProjectConfigOps(&config).uses_macos_app_bundle() {
            plans.step(
                entity,
                &mut tail,
                "Build Tailwind stylesheet",
                AutoTailwindStep {
                    platform: "desktop".into(),
                    minify: true,
                },
            );
            let mut args = vec![
                OsString::from("build"),
                "--release".into(),
                "-p".into(),
                crate::project_config::DxProjectConfigOps(&config)
                    .desktop_package()
                    .into(),
            ];
            if let Some(features) = vmux_ecs::cli::CliInvocationOps(invocation).value_os("features")
            {
                args.extend(["--features".into(), features.to_owned()]);
            }
            plans.request(
                entity,
                &mut tail,
                "Build release app",
                cargo::Run { arguments: args },
            );
            continue;
        }

        plans.step(entity, &mut tail, "Prepare native tools", NativeToolsStep);
        plans.step(
            entity,
            &mut tail,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "desktop".into(),
                minify: true,
            },
        );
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
        plans.step(
            entity,
            &mut tail,
            "Package app",
            DesktopPackageStep(profile.into()),
        );
    }
}

fn plan_mobile_release(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && (platform == "ios" && profile == "release"))
        {
            continue;
        }

        plans.step(
            entity,
            &mut tail,
            "Prepare Dioxus tools",
            DioxusStep("ios".into()),
        );
        plans.step(
            entity,
            &mut tail,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "ios".into(),
                minify: true,
            },
        );
        plans.step(entity, &mut tail, "Sign and package iOS", ReleaseIosStep);
    }
}

fn plan_mobile(mut operations: Planning, configs: Query<&DxProjectConfig>, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && ((platform == "ios" && profile != "release") || platform == "android"))
        {
            continue;
        }
        let mobile_package = configs
            .get(entity)
            .ok()
            .and_then(|cfg| cfg.targets.mobile.as_ref())
            .map(|mobile| mobile.package.clone())
            .unwrap_or_else(|| {
                configs
                    .get(entity)
                    .map(|cfg| cfg.project.name.clone())
                    .unwrap_or_default()
            });

        plans.step(
            entity,
            &mut tail,
            "Prepare Dioxus tools",
            DioxusStep(platform.into()),
        );
        plans.step(
            entity,
            &mut tail,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: platform.into(),
                minify: profile != "dev",
            },
        );
        let mut args = vec![
            "build".into(),
            format!("--{platform}").into(),
            "-p".into(),
            mobile_package.into(),
        ];
        if profile != "dev" {
            args.push("--release".into());
        }
        args.append(&mut forwarded);
        plans.request(
            entity,
            &mut tail,
            "Run tool",
            debug::Tool {
                program: "dx".into(),
                arguments: args,
            },
        );
        if platform == "ios" {
            plans.step(entity, &mut tail, "Inject iOS resources", ResourcesIosStep);
            plans.step(entity, &mut tail, "Verify iOS bundle", VerifyIosStep(false));
        }
    }
}

fn plan_web(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && (platform == "web"))
        {
            continue;
        }

        plans.step(
            entity,
            &mut tail,
            "Prepare Dioxus tools",
            DioxusStep(platform.into()),
        );
        plans.step(entity, &mut tail, "Prepare wasm optimizer", BinaryenStep);
        plans.step(
            entity,
            &mut tail,
            "Prepare stylesheet compiler",
            TailwindStep,
        );
        plans.step(entity, &mut tail, "Build stylesheet", CssStep);
        let mut args = vec!["build".into(), "--platform".into(), "web".into()];
        if profile != "dev" {
            args.extend(["--ssg".into(), "--release".into()]);
        }
        args.append(&mut forwarded);
        plans.request(
            entity,
            &mut tail,
            "Run tool",
            debug::Tool {
                program: "dx".into(),
                arguments: args,
            },
        );
        if profile != "dev" {
            plans.step(entity, &mut tail, "Publish web artifact", FlattenWebStep);
        }
    }
}

fn refuse_build(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, _tail) in &mut operations {
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build)
            && (!matches!(platform, "desktop" | "ios" | "android" | "web")))
        {
            continue;
        }

        plans.commands.entity(entity).insert((
            OperationState::Failed,
            CliResult(Err("Unsupported build platform".into())),
        ));
        continue;
    }
}

fn finish_build_plan(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("build-profile")
            .unwrap_or("dev");
        let platform = vmux_ecs::cli::CliInvocationOps(invocation)
            .value("platform")
            .unwrap_or("desktop");
        if !(dispatch.is_none()
            && (vmux_ecs::cli::CliInvocationOps(invocation).is("dx.build") || auto_build))
        {
            continue;
        }
        plans.step(
            entity,
            &mut tail,
            "Finish build storage",
            StorageFinishStep(profile.into()),
        );
        if auto_build {
            let run_label = if platform == "desktop" {
                "Launch desktop app"
            } else {
                "Run artifact"
            };
            plans.request(
                entity,
                &mut tail,
                run_label,
                debug::Run {
                    profile: profile.into(),
                    platform: platform.into(),
                    allow_build: false,
                },
            );
            plans.commands.entity(entity).remove::<AutoBuild>();
        }
        plans.commands.entity(entity).insert(Planned);
    }
}
