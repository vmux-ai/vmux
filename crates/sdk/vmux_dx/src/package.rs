use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliArgOsValue, CliInvocation, CliOutcome};

use crate::environment::EnvVar;
use crate::host_steps::{NativeRunner, NativeStep, ReadyNativeStep};
use crate::package::bundle::{BundleExecution, BundlePlan, BundlePlatform};
use crate::project_config::DxProjectConfig;
use crate::repository::Checkout;
use crate::steps::{BundleStep, CliCompileStep, CliPackageStep, DesktopPackageStep, InternalStep};
use crate::{Assigned, ExecutionSet, Settings, Stage, Started};
use version_bump::VersionBumpExecution;
use workflow as package;

pub mod bundle;
mod cli_package;
mod publication;
mod storage;
#[cfg(test)]
mod testing;
pub mod updates;
pub mod version_bump;
mod workflow;

pub struct PackageWorkflowPlugin;

impl Plugin for PackageWorkflowPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            updates::UpdatesPlugin,
            publication::PublicationPlugin,
            cli_package::CliPackagePlugin,
            workflow::PackagePlugin,
        ))
        .add_systems(Update, bump_version.before(Stage::Initialize))
        .add_systems(
            Update,
            (start_desktop, start_cli_compile, start_cli, start_internal)
                .chain()
                .in_set(ExecutionSet::Dispatch),
        )
        .add_systems(Update, run_bundle.in_set(ExecutionSet::RunNative));
    }
}

fn bump_version(
    requests: Query<(Entity, &CliInvocation), Without<CliOutcome>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &requests {
        if invocation.command != "dx.checks.bump-version" {
            continue;
        }
        let root = CliArgOsValue::from((invocation, "root"))
            .0
            .map(PathBuf::from)
            .map_or_else(env::current_dir, Ok);
        let result = match root {
            Ok(root) => VersionBumpExecution::try_from((invocation, root.as_path())).map(|_| ()),
            Err(error) => Err(error.into()),
        };
        let outcome = match result {
            Ok(()) => Ok(0),
            Err(error) => Err(error.to_string()),
        };
        commands.entity(entity).insert(CliOutcome(outcome));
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
                        EnvVar::from((&settings.0, "VMUX_APP_BUNDLE"))
                            .0
                            .unwrap_or(OsStr::new("")),
                    ),
                    format: EnvVar::from((&settings.0, "CARGO_PACKAGER_FORMAT"))
                        .0
                        .unwrap_or(OsStr::new(""))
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
                let default_dir = DxProjectConfig::try_from(&checkout.root)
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
                .map(BundlePlatform::try_from)
                .transpose()?;
            let plan = BundlePlan::try_from((checkout.root.as_path(), platform, !step.debug))?;
            BundleExecution::try_from((&plan, checkout, env)).map(|_| ())
        }) {
            break;
        }
    }
}
