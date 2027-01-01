use std::ffi::{OsStr, OsString};
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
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
use crate::environment::EnvVar;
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
            return Err(Failure::from("Compiler lint metadata exceeds 4 KiB"));
        }
        let toolchain =
            str::from_utf8(toolchain).map_err(|error| Failure::from(error.to_string()))?;
        let versions =
            str::from_utf8(versions).map_err(|error| Failure::from(error.to_string()))?;
        let toolchain: Value =
            toml::from_str(toolchain).map_err(|error| Failure::from(error.to_string()))?;
        let versions: Value =
            toml::from_str(versions).map_err(|error| Failure::from(error.to_string()))?;
        let channel = toolchain
            .get("toolchain")
            .and_then(|value| value.get("channel"))
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::from("Missing compiler lint toolchain"))?;
        let version = versions
            .get("dylint")
            .and_then(Value::as_str)
            .ok_or_else(|| Failure::from("Missing Dylint version"))?;
        if !channel.starts_with("nightly-") {
            return Err(Failure::from(
                "Compiler lints require a dated nightly toolchain",
            ));
        }
        Version::parse(version).map_err(|error| Failure::from(error.to_string()))?;
        Ok(Self {
            channel: channel.into(),
            version: version.into(),
        })
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct RequestRow {
    entity: Entity,
    request: &'static Run,
    checkout: &'static Checkout,
    settings: &'static mut Settings,
    phase: &'static mut Phase,
    sequence: &'static mut Sequence,
}

#[derive(QueryFilter)]
struct RequestFilter {
    _root: With<Root>,
    _not_io: Without<Io>,
    _incomplete: Without<Complete>,
    _unfailed: Without<Failed>,
}

fn toolchain(
    mut requests: Query<RequestRow, RequestFilter>,
    configs: Query<&Configuration>,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for mut row in &mut requests {
        if *row.phase != Phase::Toolchain {
            continue;
        }
        let Ok(configuration) = configs.get(row.entity) else {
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
            &mut *row.sequence,
            row.entity,
            None,
            RunProcess::from((
                &row.settings.0,
                row.checkout.root.as_path(),
                EnvVar::from((&row.settings.0, "RUSTUP_BIN"))
                    .0
                    .unwrap_or(OsStr::new("rustup"))
                    .to_owned(),
                args,
            )),
            (),
        )));
        *row.phase = Phase::Install;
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
    for mut row in &mut requests {
        if *row.phase != Phase::Install || facts.pending(row.entity) {
            continue;
        }
        let Ok(configuration) = configs.get(row.entity) else {
            continue;
        };
        let tools = CheckoutToolsRoot::from((row.checkout, &row.settings.0)).0;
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
            &mut *row.sequence,
            row.entity,
            None,
            RunProcess::from((
                &row.settings.0,
                row.checkout.root.as_path(),
                EnvVar::from((&row.settings.0, "CARGO_BIN"))
                    .0
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned(),
                args,
            )),
            (),
        )));
        *row.phase = Phase::Fixtures;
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
    for mut row in &mut requests {
        if *row.phase != Phase::Fixtures || facts.pending(row.entity) {
            continue;
        }
        let Ok(configuration) = configs.get(row.entity) else {
            continue;
        };
        let Some(relative) = DxProjectConfig::try_from(&row.checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *row.phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if row.request.fixtures {
            let args = vec![
                format!("+{}", configuration.channel).into(),
                "test".into(),
                "--locked".into(),
                "--lib".into(),
            ];
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                None,
                RunProcess::from((
                    &row.settings.0,
                    row.checkout.root.join(&relative).as_path(),
                    EnvVar::from((&row.settings.0, "CARGO_BIN"))
                        .0
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                )),
                (),
            )));
        }
        *row.phase = Phase::Check;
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
    for mut row in &mut requests {
        if *row.phase != Phase::Check || facts.pending(row.entity) {
            continue;
        }
        let Ok(configuration) = configs.get(row.entity) else {
            continue;
        };
        let Some(relative) = DxProjectConfig::try_from(&row.checkout.root)
            .ok()
            .and_then(|config| config.lint.dylint_path)
        else {
            *row.phase = Phase::Done;
            wake.0.wake_by_ref();
            continue;
        };
        if let Some(arguments) = &row.request.arguments {
            let mut args = vec![
                format!("+{}", configuration.channel).into(),
                "dylint".into(),
                "--path".into(),
                row.checkout.root.join(&relative).into_os_string(),
                "--".into(),
            ];
            if arguments.is_empty() {
                args.extend(["--locked", "--workspace", "--all-targets"].map(OsString::from));
            } else {
                args.extend(arguments.iter().cloned());
            }
            commands.spawn(IoRequest::from((
                &mut *row.sequence,
                row.entity,
                None,
                RunProcess::from((
                    &row.settings.0,
                    row.checkout.root.as_path(),
                    EnvVar::from((&row.settings.0, "CARGO_BIN"))
                        .0
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                )),
                (),
            )));
        }
        *row.phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Query<RequestRow, RequestFilter>, facts: Facts, mut commands: Commands) {
    for row in &mut requests {
        if *row.phase == Phase::Done && !facts.pending(row.entity) {
            commands.entity(row.entity).insert(Complete);
        }
    }
}
