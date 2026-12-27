use std::path::PathBuf;

use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::repository::Checkout;
use crate::steps::{BundleStep, CliCompileStep, CliPackageStep, DesktopPackageStep, InternalStep};
use crate::{Assigned, ExecutionSet, Settings, Started};
use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::{cli_package, workflow as package};
use crate::package::bundle::{BundlePlan, BundlePlatform};

pub(crate) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (start_desktop, start_cli_compile, start_cli, start_internal)
                .chain()
                .in_set(ExecutionSet::Dispatch),
        )
        .add_systems(Update, run_bundle.in_set(ExecutionSet::RunNative));
    }
}

fn start_desktop(
    requests: Query<(Entity, &DesktopPackageStep, &Started, &Checkout, &Settings), ReadyNativeStep>,
    mut commands: Commands,
) {
    for (entity, step, started, _, _) in &requests {
        commands.trigger(package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: package::Desktop {
                profile: step.0.clone(),
            },
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn start_cli_compile(
    requests: Query<(Entity, &CliCompileStep, &Started, &Checkout, &Settings), ReadyNativeStep>,
    mut commands: Commands,
) {
    for (entity, _, started, _, _) in &requests {
        commands.trigger(cli_package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: cli_package::Compile,
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn start_cli(
    requests: Query<(Entity, &CliPackageStep, &Started, &Checkout, &Settings), ReadyNativeStep>,
    mut commands: Commands,
) {
    for (entity, step, started, _, _) in &requests {
        commands.trigger(cli_package::Requested {
            entity,
            context: started.context,
            attempt: started.attempt,
            input: cli_package::Package { preview: step.0 },
        });
        commands.entity(entity).insert(Assigned);
    }
}

fn start_internal(
    requests: Query<(Entity, &InternalStep, &Started, &Checkout, &Settings), ReadyNativeStep>,
    mut commands: Commands,
) {
    for (entity, step, started, checkout, settings) in &requests {
        match step.task.as_str() {
            "package-binaries" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Binaries,
            }),
            "before-package" | "finalize-package" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Before {
                    app: PathBuf::from(
                        settings
                            .0
                            .get("VMUX_APP_BUNDLE")
                            .unwrap_or(std::ffi::OsStr::new("")),
                    ),
                    format: settings
                        .0
                        .get("CARGO_PACKAGER_FORMAT")
                        .unwrap_or(std::ffi::OsStr::new(""))
                        .to_owned(),
                    force: step.task == "finalize-package",
                },
            }),
            "verify-bundle" => commands.trigger(package::Requested {
                entity,
                context: started.context,
                attempt: started.attempt,
                input: package::Verify {
                    app: step
                        .arguments
                        .first()
                        .map(PathBuf::from)
                        .unwrap_or_default(),
                },
            }),
            "verify-web-bundle" => {
                let default_dir = crate::project_config::DxProjectConfig::load(&checkout.root)
                    .ok()
                    .and_then(|config| config.packaging.and_then(|pkg| pkg.web_bundle_dir))
                    .unwrap_or_else(|| "dist".into());
                commands.trigger(package::Requested {
                    entity,
                    context: started.context,
                    attempt: started.attempt,
                    input: package::Web {
                        directory: step
                            .arguments
                            .first()
                            .map(PathBuf::from)
                            .unwrap_or_else(|| checkout.root.join(default_dir)),
                    },
                });
            }
            _ => continue,
        }
        commands.entity(entity).insert(Assigned);
    }
}

fn run_bundle(steps: Query<(&BundleStep, NativeStep), ReadyNativeStep>, mut runner: NativeRunner) {
    for (step, target) in &steps {
        let step = step.clone();
        if runner.spawn(&target, "Bundle app", move |checkout, env, _, _, _| {
            let platform = step
                .platform
                .as_deref()
                .map(BundlePlatform::parse)
                .transpose()?;
            let plan = BundlePlan::resolve(&checkout.root, platform, !step.debug)?;
            plan.execute(checkout, env)
        }) {
            break;
        }
    }
}
