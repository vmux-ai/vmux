use super::{
    AutoBuild, PlanFilter, PlanRow, Planned, PushRequest, PushStep, RouteStep,
    desktop_plan::PushDesktopDevPlan,
};
use crate::steps::{
    AutoTailwindStep, BinaryenStep, CssStep, DesktopPackageStep, DioxusStep, FlattenWebStep,
    NativeToolsStep, PackageToolsStep, ReleaseIosStep, ResourcesIosStep, SeedStep,
    StorageCheckStep, StorageFinishStep, StoragePreflightStep, TailwindStep, VerifyIosStep,
};
use crate::{cargo, debug, project_config::DxProjectConfig, workspace};
use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::OperationState;
use vmux_ecs::cli::{CliArgOsValue, CliArgValue, CliOutcome};

pub(super) struct TargetsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Prepare,
    Desktop,
    MobileAndWeb,
    Finish,
}

impl bevy_app::Plugin for TargetsPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                Phase::Prepare,
                Phase::Desktop,
                Phase::MobileAndWeb,
                Phase::Finish,
            )
                .chain()
                .in_set(RouteStep::Targets),
        )
        .add_systems(
            Update,
            (
                (plan_provider, prepare_build)
                    .chain()
                    .in_set(Phase::Prepare),
                (plan_desktop_dev, plan_desktop_package)
                    .chain()
                    .in_set(Phase::Desktop),
                (plan_mobile_release, plan_mobile, plan_web)
                    .chain()
                    .in_set(Phase::MobileAndWeb),
                (refuse_build, finish_build_plan)
                    .chain()
                    .in_set(Phase::Finish),
            ),
        );
    }
}

fn plan_provider(
    operations: Query<PlanRow, PlanFilter>,
    providers: Query<&workspace::Provider>,
    mut commands: Commands,
) {
    for row in &operations {
        let Some(dispatch) = row.dispatch else {
            continue;
        };
        let Ok(provider) = providers.get(dispatch.provider) else {
            continue;
        };
        commands.queue(PushRequest::from((
            row.entity,
            "Check available build space",
            debug::Capacity {
                minimum: row.storage.policy.minimum,
            },
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Acquire target lock",
            debug::Acquire { inherit: false },
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Check available build space",
            debug::Capacity {
                minimum: row.storage.policy.minimum,
            },
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Build workspace CLI provider",
            debug::Compile {
                package: provider.package.clone(),
                binary: provider.binary.clone(),
                manifest: provider.cargo.clone(),
            },
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Publish workspace CLI executable snapshot",
            debug::Snapshot {
                binary: provider.binary.clone(),
            },
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Run workspace CLI provider",
            debug::Invoke {
                arguments: dispatch.arguments.clone(),
            },
        )));
        commands.entity(row.entity).insert(Planned);
    }
}

fn prepare_build(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let fresh_build = (row.invocation.command == "dx.build") && row.tail.0.is_none();
        if !(row.dispatch.is_none() && (fresh_build || row.auto_build)) {
            continue;
        }
        commands.queue(PushStep::from((
            row.entity,
            "Check build storage",
            StorageCheckStep,
        )));
        if !row.auto_build {
            commands.queue(PushRequest::from((
                row.entity,
                "Acquire target lock",
                debug::Acquire { inherit: true },
            )));
        }
        commands.queue(PushStep::from((row.entity, "Seed target cache", SeedStep)));
        commands.queue(PushStep::from((
            row.entity,
            "Check build storage",
            StoragePreflightStep,
        )));
    }
}

fn plan_desktop_dev(
    operations: Query<PlanRow, PlanFilter>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && (platform == "desktop" && profile == "dev"))
        {
            continue;
        }
        let config = configs.get(row.entity).cloned().unwrap_or_default();
        if !config.targets.uses_macos_app_bundle() {
            commands.queue(PushStep::from((
                row.entity,
                "Build Tailwind stylesheet",
                AutoTailwindStep {
                    platform: "desktop".into(),
                    minify: false,
                },
            )));
            commands.queue(PushRequest::from((
                row.entity,
                "Invalidate old artifact",
                debug::Clear,
            )));
            let mut args = vec![
                "build".into(),
                "-p".into(),
                config.targets.desktop_package(&config.project.name).into(),
            ];
            if let Some(desktop) = &config.targets.desktop
                && let Some(bin) = desktop.bin.as_deref()
            {
                args.extend(["--bin".into(), bin.into()]);
            }
            if let Some(features) = CliArgOsValue::from((row.invocation, "features")).0 {
                args.extend(["--features".into(), features.to_owned()]);
            }
            if let Some(forwarded) = row.invocation.arguments.get("forward") {
                args.extend(forwarded.iter().cloned());
            }
            commands.queue(PushRequest::from((
                row.entity,
                "Build desktop app",
                cargo::Run { arguments: args },
            )));
            commands.queue(PushRequest::from((
                row.entity,
                "Verify and publish debug artifact",
                debug::Publish,
            )));
            continue;
        }
        commands.queue(PushDesktopDevPlan {
            entity: row.entity,
            invocation: row.invocation.clone(),
            config,
            forwarded: row
                .invocation
                .arguments
                .get("forward")
                .cloned()
                .unwrap_or_default(),
        });
    }
}

fn plan_desktop_package(
    operations: Query<PlanRow, PlanFilter>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && (platform == "desktop" && profile != "dev"))
        {
            continue;
        }
        let config = configs.get(row.entity).cloned().unwrap_or_default();
        if !config.targets.uses_macos_app_bundle() {
            commands.queue(PushStep::from((
                row.entity,
                "Build Tailwind stylesheet",
                AutoTailwindStep {
                    platform: "desktop".into(),
                    minify: true,
                },
            )));
            let mut args = vec![
                "build".into(),
                "--release".into(),
                "-p".into(),
                config.targets.desktop_package(&config.project.name).into(),
            ];
            if let Some(features) = CliArgOsValue::from((row.invocation, "features")).0 {
                args.extend(["--features".into(), features.to_owned()]);
            }
            commands.queue(PushRequest::from((
                row.entity,
                "Build release app",
                cargo::Run { arguments: args },
            )));
            continue;
        }

        commands.queue(PushStep::from((
            row.entity,
            "Prepare native tools",
            NativeToolsStep,
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "desktop".into(),
                minify: true,
            },
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Prepare packaging tools",
            PackageToolsStep,
        )));
        commands.queue(PushRequest::from((
            row.entity,
            "Prepare signing identity",
            debug::ResolveIdentity { print: false },
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Package app",
            DesktopPackageStep(profile.into()),
        )));
    }
}

fn plan_mobile_release(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && (platform == "ios" && profile == "release"))
        {
            continue;
        }

        commands.queue(PushStep::from((
            row.entity,
            "Prepare Dioxus tools",
            DioxusStep("ios".into()),
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: "ios".into(),
                minify: true,
            },
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Sign and package iOS",
            ReleaseIosStep,
        )));
    }
}

fn plan_mobile(
    operations: Query<PlanRow, PlanFilter>,
    configs: Query<&DxProjectConfig>,
    mut commands: Commands,
) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && ((platform == "ios" && profile != "release") || platform == "android"))
        {
            continue;
        }
        let mobile_package = match configs.get(row.entity) {
            Ok(cfg) => cfg
                .targets
                .mobile
                .as_ref()
                .map_or_else(|| cfg.project.name.clone(), |m| m.package.clone()),
            Err(_) => String::new(),
        };

        commands.queue(PushStep::from((
            row.entity,
            "Prepare Dioxus tools",
            DioxusStep(platform.into()),
        )));
        commands.queue(PushStep::from((
            row.entity,
            "Build Tailwind stylesheet",
            AutoTailwindStep {
                platform: platform.into(),
                minify: profile != "dev",
            },
        )));
        let mut args = vec![
            "build".into(),
            format!("--{platform}").into(),
            "-p".into(),
            mobile_package.into(),
        ];
        if profile != "dev" {
            args.push("--release".into());
        }
        if let Some(forwarded) = row.invocation.arguments.get("forward") {
            args.extend(forwarded.iter().cloned());
        }
        commands.queue(PushRequest::from((
            row.entity,
            "Run tool",
            debug::Tool {
                program: "dx".into(),
                arguments: args,
            },
        )));
        if platform == "ios" {
            commands.queue(PushStep::from((
                row.entity,
                "Inject iOS resources",
                ResourcesIosStep,
            )));
            commands.queue(PushStep::from((
                row.entity,
                "Verify iOS bundle",
                VerifyIosStep(false),
            )));
        }
    }
}

fn plan_web(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && (platform == "web"))
        {
            continue;
        }

        commands.queue(PushStep::from((
            row.entity,
            "Prepare Dioxus tools",
            DioxusStep(platform.into()),
        )));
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
        let mut args = vec!["build".into(), "--platform".into(), "web".into()];
        if profile != "dev" {
            args.extend(["--ssg".into(), "--release".into()]);
        }
        if let Some(forwarded) = row.invocation.arguments.get("forward") {
            args.extend(forwarded.iter().cloned());
        }
        commands.queue(PushRequest::from((
            row.entity,
            "Run tool",
            debug::Tool {
                program: "dx".into(),
                arguments: args,
            },
        )));
        if profile != "dev" {
            commands.queue(PushStep::from((
                row.entity,
                "Publish web artifact",
                FlattenWebStep,
            )));
        }
    }
}

fn refuse_build(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none()
            && ((row.invocation.command == "dx.build") || row.auto_build)
            && (!matches!(platform, "desktop" | "ios" | "android" | "web")))
        {
            continue;
        }

        commands.entity(row.entity).insert((
            OperationState::Failed,
            CliOutcome(Err("Unsupported build platform".into())),
        ));
    }
}

fn finish_build_plan(operations: Query<PlanRow, PlanFilter>, mut commands: Commands) {
    for row in &operations {
        let profile = CliArgValue::from((row.invocation, "build-profile"))
            .0
            .unwrap_or("dev");
        let platform = CliArgValue::from((row.invocation, "platform"))
            .0
            .unwrap_or("desktop");
        if !(row.dispatch.is_none() && ((row.invocation.command == "dx.build") || row.auto_build)) {
            continue;
        }
        commands.queue(PushStep::from((
            row.entity,
            "Finish build storage",
            StorageFinishStep(profile.into()),
        )));
        if row.auto_build {
            let run_label = if platform == "desktop" {
                "Launch desktop app"
            } else {
                "Run artifact"
            };
            commands.queue(PushRequest::from((
                row.entity,
                run_label,
                debug::Run {
                    profile: profile.into(),
                    platform: platform.into(),
                    allow_build: false,
                },
            )));
            commands.entity(row.entity).remove::<AutoBuild>();
        }
        commands.entity(row.entity).insert(Planned);
    }
}
