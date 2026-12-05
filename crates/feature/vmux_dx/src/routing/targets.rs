use super::AutoBuild;
use super::Planned;
use super::Planning;
use super::Plans;
use super::RouteStep;
use crate::cargo;
use crate::debug;
use crate::steps::AutoTailwindStep;
use crate::steps::BinaryenStep;
use crate::steps::CssStep;
use crate::steps::DesktopPackageStep;
use crate::steps::DioxusStep;
use crate::steps::FlattenWebStep;
use crate::steps::HelperStep;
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
use std::ffi::OsStr;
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
                minimum: storage.policy().minimum,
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
                minimum: storage.policy().minimum,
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
        let fresh_build = invocation.is("dx.build") && tail.0.is_none();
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

fn plan_desktop_dev(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none()
            && (invocation.is("dx.build") || auto_build)
            && (platform == "desktop" && profile == "dev"))
        {
            continue;
        }

        plans.step(entity, &mut tail, "Prepare native tools", NativeToolsStep);
        plans.step(
            entity,
            &mut tail,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "desktop".into(),
                minify: false,
            },
        );
        plans.request(
            entity,
            &mut tail,
            "Prepare signing identity",
            debug::IdentityRequest { print: false },
        );
        plans.step(entity, &mut tail, "Prepare CEF helper", HelperStep);
        plans.request(entity, &mut tail, "Invalidate old artifact", debug::Clear);
        plans.request(
            entity,
            &mut tail,
            "Build CLI & VM binaries",
            cargo::Run::new(&["build", "-p", "vmux_cli", "-p", "vmux_vm"]),
        );
        plans.request(
            entity,
            &mut tail,
            "Build service daemon",
            cargo::Run::new(&[
                "build",
                "-p",
                "vmux_app",
                "--bin",
                "vmux_service",
                "--features",
                "service-daemon",
            ]),
        );
        let mut args = if cfg!(target_os = "macos") {
            vec!["rustc", "-p", "vmux_desktop", "--bin", "vmux_desktop"]
        } else {
            vec!["build", "-p", "vmux_desktop"]
        }
        .into_iter()
        .map(OsString::from)
        .collect::<Vec<_>>();
        args.extend(["--no-default-features".into(), "--features".into()]);
        args.push(
            invocation
                .value_os("features")
                .unwrap_or(OsStr::new("dev,full"))
                .to_owned(),
        );
        args.append(&mut forwarded);
        if cfg!(target_os = "macos") {
            args.extend(["--", "-C", "link-arg=-Wl,-headerpad,1000"].map(OsString::from));
        }
        plans.request(
            entity,
            &mut tail,
            "Build desktop app",
            cargo::Run { arguments: args },
        );
        if cfg!(target_os = "macos") {
            plans.request(entity, &mut tail, "Sign debug binaries", debug::Sign);
            plans.request(entity, &mut tail, "Bundle debug app", debug::Bundle);
        }
        plans.request(
            entity,
            &mut tail,
            "Verify and publish debug artifact",
            debug::Publish,
        );
    }
}

fn plan_desktop_package(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        if !(dispatch.is_none()
            && (invocation.is("dx.build") || auto_build)
            && (platform == "desktop" && profile != "dev"))
        {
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
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        if !(dispatch.is_none()
            && (invocation.is("dx.build") || auto_build)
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

fn plan_mobile(mut operations: Planning, mut plans: Plans) {
    for (entity, invocation, dispatch, _storage, auto_build, mut tail) in &mut operations {
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none()
            && (invocation.is("dx.build") || auto_build)
            && ((platform == "ios" && profile != "release") || platform == "android"))
        {
            continue;
        }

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
            "vmux_mobile".into(),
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
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        let mut forwarded = invocation
            .arguments
            .get("forward")
            .cloned()
            .unwrap_or_default();
        if !(dispatch.is_none() && (invocation.is("dx.build") || auto_build) && (platform == "web"))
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
        let platform = invocation.value("platform").unwrap_or("desktop");
        if !(dispatch.is_none()
            && (invocation.is("dx.build") || auto_build)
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
        let profile = invocation.value("profile").unwrap_or("dev");
        let platform = invocation.value("platform").unwrap_or("desktop");
        if !(dispatch.is_none() && (invocation.is("dx.build") || auto_build)) {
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
