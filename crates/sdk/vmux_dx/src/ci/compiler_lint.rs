use std::ffi::{OsStr, OsString};
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use semver::Version;
use toml::Value;
use vmux_ecs::JobWake;

use crate::Settings;
use crate::ci::storage::compiler_lint_jobs::{CompilerPayload, Prepare, Read};
use crate::debug::jobs::{Done, FileBytes, RunProcess};
use crate::debug::{
    Complete, DebugIoJobPlugin, Facts, Failed, Io, IoRequest, Requested, Root, Sequence, Stage,
    Work,
};
use crate::execution::Failure;
use crate::project_config::DxProjectConfig;
use crate::repository::{Checkout, CheckoutToolsRoot};

pub(crate) use state::Run;
use state::{CapacitySlot, Directories, Lock, Phase, ToolchainFile, VersionFile};

mod setup;
mod state;
#[cfg(test)]
mod tests;

pub(crate) struct CompilerLintPlugin;

impl bevy_app::Plugin for CompilerLintPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(accept)
            .add_plugins((
                DebugIoJobPlugin::<Prepare, (), Done, CompilerPayload<()>>::default(),
                DebugIoJobPlugin::<Read, Vec<u8>, FileBytes, CompilerPayload<Vec<u8>>>::default(),
                setup::SetupPlugin,
            ))
            .configure_sets(
                Update,
                (Step::Setup, Step::Execute).chain().in_set(Stage::Decide),
            )
            .configure_sets(
                Update,
                (ExecStep::Install, ExecStep::Run)
                    .chain()
                    .in_set(Step::Execute),
            )
            .add_systems(
                Update,
                (toolchain, install).chain().in_set(ExecStep::Install),
            )
            .add_systems(
                Update,
                (fixtures, check, finish).chain().in_set(ExecStep::Run),
            );
    }
}

fn accept(request: On<Requested<Run>>, requests: Query<(), With<Work>>, mut commands: Commands) {
    if requests.contains(request.entity) {
        return;
    }
    commands
        .entity(request.entity)
        .insert(request.request.clone());
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Setup,
    Execute,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ExecStep {
    Install,
    Run,
}

#[derive(Component, Clone)]
pub(super) struct Configuration {
    pub(super) channel: String,
    pub(super) version: String,
}

impl TryFrom<(&[u8], &[u8])> for Configuration {
    type Error = Failure;

    fn try_from((toolchain, versions): (&[u8], &[u8])) -> Result<Self, Failure> {
        if toolchain.len() > 4096 || versions.len() > 4096 {
            return Err(Failure::message("Compiler lint metadata exceeds 4 KiB"));
        }
        let toolchain =
            str::from_utf8(toolchain).map_err(|error| Failure::message(error.to_string()))?;
        let versions =
            str::from_utf8(versions).map_err(|error| Failure::message(error.to_string()))?;
        let toolchain: Value =
            toml::from_str(toolchain).map_err(|error| Failure::message(error.to_string()))?;
        let versions: Value =
            toml::from_str(versions).map_err(|error| Failure::message(error.to_string()))?;
        let channel = toolchain
            .get("toolchain")
            .and_then(|value| value.get("channel"))
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::message("Missing compiler lint toolchain"))?;
        let version = versions
            .get("dylint")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::message("Missing Dylint version"))?;
        if !channel.starts_with("nightly-") {
            return Err(Failure::message(
                "Compiler lints require a dated nightly toolchain",
            ));
        }
        Version::parse(version).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self {
            channel: channel.into(),
            version: version.into(),
        })
    }
}

type RequestRow = (
    Entity,
    &'static Run,
    &'static Checkout,
    &'static mut Settings,
    &'static mut Phase,
    &'static mut Sequence,
);

type RequestFilter = (With<Root>, Without<Io>, Without<Complete>, Without<Failed>);

fn toolchain(
    mut requests: Query<RequestRow, RequestFilter>,
    configs: Query<&Configuration>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Toolchain {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let args = [
            "toolchain",
            "install",
            &configuration.channel,
            "--profile",
            "minimal",
            "--component",
            "rustc-dev,llvm-tools-preview,rustfmt",
            "--no-self-update",
        ]
        .map(OsString::from)
        .to_vec();
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            RunProcess::from((
                &settings.0,
                checkout.root.as_path(),
                settings
                    .0
                    .get("RUSTUP_BIN")
                    .unwrap_or(OsStr::new("rustup"))
                    .to_owned(),
                args,
            )),
            (),
        )));
        *phase = Phase::Install;
        wake.0.wake_by_ref();
    }
}

fn install(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, _, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Install || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let tools = CheckoutToolsRoot::from((checkout, &settings.0)).0;
        let args = vec![
            format!("+{}", configuration.channel).into(),
            "install".into(),
            "cargo-dylint".into(),
            "dylint-link".into(),
            "--version".into(),
            configuration.version.clone().into(),
            "--locked".into(),
            "--root".into(),
            tools.join(".vmux/dylint").into_os_string(),
            "--target-dir".into(),
            tools.join(".vmux/dylint-cargo").into_os_string(),
        ];
        commands.spawn(IoRequest::from((
            &mut *sequence,
            entity,
            None,
            RunProcess::from((
                &settings.0,
                checkout.root.as_path(),
                settings
                    .0
                    .get("CARGO_BIN")
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned(),
                args,
            )),
            (),
        )));
        *phase = Phase::Fixtures;
        wake.0.wake_by_ref();
    }
}

fn fixtures(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Fixtures || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let Some(relative) = DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if request.fixtures {
            let args = vec![
                format!("+{}", configuration.channel).into(),
                "test".into(),
                "--locked".into(),
                "--lib".into(),
            ];
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                RunProcess::from((
                    &settings.0,
                    checkout.root.join(&relative).as_path(),
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                )),
                (),
            )));
        }
        *phase = Phase::Check;
        wake.0.wake_by_ref();
    }
}

fn check(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        if *phase != Phase::Check || facts.pending(entity) {
            continue;
        }
        let Ok(configuration) = configs.get(entity) else {
            continue;
        };
        let Some(relative) = DxProjectConfig::load(&checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if let Some(arguments) = &request.arguments {
            let mut args = vec![
                format!("+{}", configuration.channel).into(),
                "dylint".into(),
                "--path".into(),
                checkout.root.join(&relative).into_os_string(),
                "--".into(),
            ];
            if arguments.is_empty() {
                args.extend(["--locked", "--workspace", "--all-targets"].map(OsString::from));
            } else {
                args.extend(arguments.iter().cloned());
            }
            commands.spawn(IoRequest::from((
                &mut *sequence,
                entity,
                None,
                RunProcess::from((
                    &settings.0,
                    checkout.root.as_path(),
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                )),
                (),
            )));
        }
        *phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Query<RequestRow, RequestFilter>, facts: Facts, mut commands: Commands) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase == Phase::Done && !facts.pending(entity) {
            commands.entity(entity).insert(Complete);
        }
    }
}
