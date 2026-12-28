use std::ffi::{OsStr, OsString};
use std::str;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use semver::Version;
use toml::Value;
use vmux_ecs::{JobWake, OperationState, Order};

use crate::Settings;
use crate::ci::storage::compiler_lint_jobs::{CompilerPayload, Prepare, Read};
use crate::debug::jobs::{AcquiredLock, Done, FileBytes, RunProcess, ToolOutput};
use crate::debug::{
    Complete, DebugIoJobPlugin, Facts, Failed, Io, IoWriter, Requested, Root, Sequence, Stage, Work,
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

impl Configuration {
    pub(super) fn parse(toolchain: &[u8], versions: &[u8]) -> Result<Self, Failure> {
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

type FileRow = (
    &'static FileBytes,
    &'static Read,
    &'static ChildOf,
    &'static Order,
    &'static OperationState,
);

#[derive(SystemParam)]
struct Outputs<'w, 's> {
    toolchain: Query<'w, 's, FileRow, (With<Io>, With<ToolchainFile>)>,
    versions: Query<'w, 's, FileRow, (With<Io>, With<VersionFile>)>,
    locks: Query<
        'w,
        's,
        (
            Entity,
            &'static AcquiredLock,
            &'static ChildOf,
            &'static Order,
            &'static OperationState,
        ),
        (With<Io>, With<Lock>),
    >,
    capacities: Query<
        'w,
        's,
        (
            &'static ToolOutput,
            &'static ChildOf,
            &'static Order,
            &'static OperationState,
        ),
        (With<Io>, With<CapacitySlot>),
    >,
    directories: Query<
        'w,
        's,
        (&'static Prepare, &'static ChildOf, &'static OperationState),
        (With<Io>, With<Directories>, With<Done>),
    >,
}

impl Outputs<'_, '_> {
    fn bytes<'a, R: Component>(
        &self,
        files: &'a Query<'_, '_, FileRow, (With<Io>, With<R>)>,
        owner: Entity,
    ) -> Option<&'a FileBytes> {
        let mut latest = None;
        for (value, _, parent, order, state) in files {
            if parent.parent() != owner || *state != OperationState::Succeeded {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(_, previous)| order.0 > *previous)
            {
                latest = Some((value, order.0));
            }
        }
        Some(latest?.0)
    }

    fn lock(&self, owner: Entity) -> Option<(Entity, &AcquiredLock)> {
        let mut latest = None;
        for (entity, value, parent, order, state) in &self.locks {
            if parent.parent() != owner || *state != OperationState::Succeeded {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(_, _, previous)| order.0 > *previous)
            {
                latest = Some((entity, value, order.0));
            }
        }
        let (entity, value, _) = latest?;
        Some((entity, value))
    }

    fn capacity(&self, owner: Entity) -> Option<&ToolOutput> {
        let mut latest = None;
        for (value, parent, order, state) in &self.capacities {
            if parent.parent() != owner || *state != OperationState::Succeeded {
                continue;
            }
            if latest
                .as_ref()
                .is_none_or(|(_, previous)| order.0 > *previous)
            {
                latest = Some((value, order.0));
            }
        }
        Some(latest?.0)
    }

    fn prepared(&self, owner: Entity) -> bool {
        self.directories.iter().any(|(_, parent, state)| {
            parent.parent() == owner && *state == OperationState::Succeeded
        })
    }
}

fn toolchain(
    mut requests: Query<RequestRow, RequestFilter>,
    configs: Query<&Configuration>,
    mut io: IoWriter,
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
        io.request(
            &mut sequence,
            entity,
            &mut None,
            RunProcess::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("RUSTUP_BIN")
                    .unwrap_or(OsStr::new("rustup"))
                    .to_owned(),
                args,
            ),
            (),
            false,
        );
        *phase = Phase::Install;
        wake.0.wake_by_ref();
    }
}

fn install(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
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
        io.request(
            &mut sequence,
            entity,
            &mut None,
            RunProcess::new(
                &settings.0,
                &checkout.root,
                settings
                    .0
                    .get("CARGO_BIN")
                    .unwrap_or(OsStr::new("cargo"))
                    .to_owned(),
                args,
            ),
            (),
            false,
        );
        *phase = Phase::Fixtures;
        wake.0.wake_by_ref();
    }
}

fn fixtures(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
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
            io.request(
                &mut sequence,
                entity,
                &mut None,
                RunProcess::new(
                    &settings.0,
                    &checkout.root.join(&relative),
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                ),
                (),
                false,
            );
        }
        *phase = Phase::Check;
        wake.0.wake_by_ref();
    }
}

fn check(
    mut requests: Query<RequestRow, RequestFilter>,
    facts: Facts,
    configs: Query<&Configuration>,
    mut io: IoWriter,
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
            io.request(
                &mut sequence,
                entity,
                &mut None,
                RunProcess::new(
                    &settings.0,
                    &checkout.root,
                    settings
                        .0
                        .get("CARGO_BIN")
                        .unwrap_or(OsStr::new("cargo"))
                        .to_owned(),
                    args,
                ),
                (),
                false,
            );
        }
        *phase = Phase::Done;
        wake.0.wake_by_ref();
    }
}

fn finish(mut requests: Query<RequestRow, RequestFilter>, facts: Facts, mut io: IoWriter) {
    for (entity, _, _, _, phase, _) in &mut requests {
        if *phase == Phase::Done && !facts.pending(entity) {
            io.commands.entity(entity).insert(Complete);
        }
    }
}
