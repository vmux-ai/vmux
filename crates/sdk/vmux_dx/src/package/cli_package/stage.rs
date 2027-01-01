use std::ffi::{OsStr, OsString};
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;

use super::{
    Compile, Complete, DecideStep, Failed, Io, IoBundle, Owner, Package, Phase, Purpose, Received,
    Scope, Version,
};
use crate::environment::{EnvVar, RequiredEnvVar};
use crate::execution::Failure;
use crate::package::storage::cli_jobs::{CreateTemporary, Directory};
use crate::platform::Host;
use crate::storage_runtime::jobs::{Capture, Done, FileBytes, ReadFile, ToolOutput};
use crate::tooling::jobs::CreateDirectory;
use crate::{CheckoutSettings, CheckoutSettingsItem};

pub(super) struct StagePlugin;

impl bevy_app::Plugin for StagePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (compile, (prepare, create_staging).chain())
                .chain()
                .in_set(DecideStep::Stage),
        );
    }
}

fn compile(
    mut requests: Query<(Entity, &Scope, &mut Phase), (Without<Failed>, Without<Complete>)>,
    compilations: Query<(), With<Compile>>,
    contexts: Query<CheckoutSettings>,
    outputs: Query<(Entity, &Owner, &Io, &ToolOutput), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, mut phase) in &mut requests {
        if !compilations.contains(entity) {
            continue;
        }
        if *phase == Phase::Start {
            if !Host::IS_MACOS_ARM64 {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Standalone CLI release packaging currently targets macOS aarch64",
                )));
                continue;
            }
            let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context)
            else {
                continue;
            };
            if let Err(error) =
                RequiredEnvVar::try_from((&settings.0, "VMUX_UPDATE_PUBLIC_KEY")).map(|v| v.0)
            {
                commands.entity(entity).insert(Failed(Failure::from(error)));
                continue;
            }
            let mut environment = settings.0.clone();
            environment.values.remove(OsStr::new("CARGO_BUILD_TARGET"));
            environment
                .values
                .remove(OsStr::new("CARGO_ENCODED_RUSTFLAGS"));
            environment.values.remove(OsStr::new("RUSTFLAGS"));
            let program = EnvVar::from((&environment, "CARGO_BIN"))
                .0
                .unwrap_or(OsStr::new("cargo"))
                .to_owned();
            let config = crate::project_config::DxProjectConfig::try_from(&checkout.root)
                .unwrap_or_default();
            let cli_package = config
                .targets
                .cli
                .as_ref()
                .map(|cli| cli.package.as_str())
                .or(config.workspace.cli_package.as_deref())
                .unwrap_or("cli");
            let standalone_features = config
                .targets
                .cli
                .as_ref()
                .and_then(|cli| cli.standalone_features.as_deref())
                .unwrap_or("dx");
            let mut arguments = [
                "build",
                "--locked",
                "--release",
                "-p",
                cli_package,
                "--no-default-features",
                "--features",
                standalone_features,
                "--target",
                "aarch64-apple-darwin",
                "--target-dir",
            ]
            .map(OsString::from)
            .to_vec();
            arguments.push(checkout.target.clone().into_os_string());
            *phase = Phase::Compiling;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::Compile,
                Capture {
                    environment,
                    directory: checkout.root.clone(),
                    program,
                    arguments,
                },
            )));
        }
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity || !matches!(purpose.purpose, Purpose::Compile) {
                continue;
            }
            if output.0.status.success() {
                commands.entity(entity).insert(Complete);
            } else {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from(output.0.status)));
            }
            commands.entity(receipt).despawn();
        }
    }
}

fn prepare(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<CheckoutSettings>,
    bytes_receipts: Query<(Entity, &Owner, &Io, &FileBytes), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, package, mut phase) in &mut requests {
        let Ok(CheckoutSettingsItem { checkout, settings }) = contexts.get(scope.context) else {
            continue;
        };
        if *phase == Phase::Start {
            if !Host::IS_MACOS_ARM64 {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Standalone CLI release packaging currently targets macOS aarch64",
                )));
                continue;
            }
            *phase = Phase::Version;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::Version,
                ReadFile(checkout.root.join("Cargo.toml")),
            )));
        }
        for (receipt, owner, purpose, bytes) in &bytes_receipts {
            if owner.0 != entity
                || !matches!(purpose.purpose, Purpose::Version)
                || *phase != Phase::Version
            {
                continue;
            }
            let version = str::from_utf8(&bytes.0)
                .ok()
                .and_then(|text| text.parse::<toml::Table>().ok())
                .and_then(|value| {
                    value
                        .get("workspace")?
                        .get("package")?
                        .get("version")?
                        .as_str()
                        .map(str::to_owned)
                });
            let Some(version) = version else {
                commands
                    .entity(entity)
                    .insert(Failed(Failure::from("Missing workspace version")));
                commands.entity(receipt).despawn();
                continue;
            };
            let name = if package.preview {
                "vmux-cli-nightly-aarch64-apple-darwin.tar.gz".into()
            } else {
                format!("vmux-cli-v{version}-aarch64-apple-darwin.tar.gz")
            };
            commands
                .entity(entity)
                .insert((Version(version), Name::new(name)));
            let mut environment = settings.0.clone();
            environment
                .values
                .insert(("VMUX_CLI_UPDATE_HANDOFF").into(), ("1").into());
            *phase = Phase::Probe;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::Probe,
                Capture {
                    environment,
                    directory: checkout.root.clone(),
                    program: checkout
                        .target
                        .join("aarch64-apple-darwin/release/vmux")
                        .into_os_string(),
                    arguments: vec!["--version".into()],
                },
            )));
            commands.entity(receipt).despawn();
        }
    }
}

fn create_staging(
    mut requests: Query<
        (Entity, &Scope, &Package, &mut Phase, Option<&Version>),
        (Without<Failed>, Without<Complete>),
    >,
    contexts: Query<CheckoutSettings>,
    outputs: Query<(Entity, &Owner, &Io, &ToolOutput), With<Received>>,
    done: Query<(Entity, &Owner, &Io, &Done), With<Received>>,
    temporary: Query<(Entity, &Owner, &Io, &Directory), With<Received>>,
    mut commands: Commands,
) {
    for (entity, scope, _package, mut phase, version) in &mut requests {
        let Ok(CheckoutSettingsItem { checkout, .. }) = contexts.get(scope.context) else {
            continue;
        };
        for (receipt, owner, purpose, output) in &outputs {
            if owner.0 != entity
                || !matches!(purpose.purpose, Purpose::Probe)
                || *phase != Phase::Probe
            {
                continue;
            }
            let Some(version) = version else {
                continue;
            };
            if !output.0.status.success()
                || str::from_utf8(&output.0.stdout).ok().map(str::trim)
                    != Some(format!("vmux {}", version.0).as_str())
            {
                commands.entity(entity).insert(Failed(Failure::from(
                    "Standalone release CLI does not match the workspace version",
                )));
            } else {
                *phase = Phase::Directory;
                commands.spawn(IoBundle::from((
                    entity,
                    Purpose::Directory,
                    CreateDirectory(
                        crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                    ),
                )));
            }
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, purpose, _) in &done {
            if owner.0 != entity
                || !matches!(purpose.purpose, Purpose::Directory)
                || *phase != Phase::Directory
            {
                continue;
            }
            *phase = Phase::Temporary;
            commands.spawn(IoBundle::from((
                entity,
                Purpose::Temporary,
                CreateTemporary {
                    parent: crate::repository::CheckoutDirectory::from((checkout, "release")).0,
                    prefix: ".cli-release".into(),
                },
            )));
            commands.entity(receipt).despawn();
        }
        for (receipt, owner, _, directory) in &temporary {
            if owner.0 == entity && *phase == Phase::Temporary {
                commands.entity(entity).insert(directory.clone());
                *phase = Phase::SignBinary;
                commands.entity(receipt).despawn();
            }
        }
    }
}
