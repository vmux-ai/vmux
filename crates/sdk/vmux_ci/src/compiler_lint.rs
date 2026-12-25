use std::ffi::OsString;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationState, Order};

use vmux_dx::Settings;
use vmux_dx::debug::jobs::{AcquiredLock, Done, FileBytes, ToolOutput};
use vmux_dx::debug::{
    Complete, DebugIoJobPlugin, Failed, Io, Request, Requested, Root, Sequence, Stage,
};
use vmux_dx::execution::Failure;
use vmux_dx::repository::Checkout;

use crate::storage::compiler_lint_jobs::{CompilerPayload, Prepare, Read};

mod execution;
mod setup;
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
                execution::ExecutionPlugin,
            ))
            .configure_sets(
                Update,
                (Step::Setup, Step::Execute).chain().in_set(Stage::Decide),
            );
    }
}

fn accept(request: On<Requested<Run>>, requests: Query<(), With<Request>>, mut commands: Commands) {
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

#[derive(Component, Clone)]
#[require(vmux_dx::debug::Request, Phase)]
pub(crate) struct Run {
    pub fixtures: bool,
    pub arguments: Option<Vec<OsString>>,
}

#[derive(Component, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    #[default]
    Read,
    Configure,
    Prepare,
    GuardBefore,
    CapacityBefore,
    Acquire,
    Adopt,
    GuardAfter,
    CapacityAfter,
    Toolchain,
    Install,
    Fixtures,
    Check,
    Done,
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
            std::str::from_utf8(toolchain).map_err(|error| Failure::message(error.to_string()))?;
        let versions =
            std::str::from_utf8(versions).map_err(|error| Failure::message(error.to_string()))?;
        let toolchain: toml::Value =
            toml::from_str(toolchain).map_err(|error| Failure::message(error.to_string()))?;
        let versions: toml::Value =
            toml::from_str(versions).map_err(|error| Failure::message(error.to_string()))?;
        let channel = toolchain
            .get("toolchain")
            .and_then(|value| value.get("channel"))
            .and_then(toml::Value::as_str)
            .ok_or_else(|| Failure::message("Missing compiler lint toolchain"))?;
        let version = versions
            .get("dylint")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| Failure::message("Missing Dylint version"))?;
        if !channel.starts_with("nightly-") {
            return Err(Failure::message(
                "Compiler lints require a dated nightly toolchain",
            ));
        }
        semver::Version::parse(version).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self {
            channel: channel.into(),
            version: version.into(),
        })
    }
}

#[derive(Component)]
pub(super) struct ToolchainFile;
#[derive(Component)]
pub(super) struct VersionFile;
#[derive(Component)]
pub(super) struct Lock;
#[derive(Component)]
pub(super) struct Directories;
#[derive(Component)]
pub(super) struct CapacitySlot;
pub(super) type RequestRow = (
    Entity,
    &'static Run,
    &'static Checkout,
    &'static mut Settings,
    &'static mut Phase,
    &'static mut Sequence,
);

pub(super) type RequestFilter = (With<Root>, Without<Io>, Without<Complete>, Without<Failed>);

pub(super) type FileRow = (
    &'static FileBytes,
    &'static Read,
    &'static ChildOf,
    &'static Order,
    &'static OperationState,
);

#[derive(SystemParam)]
pub(super) struct Outputs<'w, 's> {
    pub(super) toolchain: Query<'w, 's, FileRow, (With<Io>, With<ToolchainFile>)>,
    pub(super) versions: Query<'w, 's, FileRow, (With<Io>, With<VersionFile>)>,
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
    pub(super) fn bytes<'a, R: Component>(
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

    pub(super) fn lock(&self, owner: Entity) -> Option<(Entity, &AcquiredLock)> {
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

    pub(super) fn capacity(&self, owner: Entity) -> Option<&ToolOutput> {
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

    pub(super) fn prepared(&self, owner: Entity) -> bool {
        self.directories.iter().any(|(_, parent, state)| {
            parent.parent() == owner && *state == OperationState::Succeeded
        })
    }
}
