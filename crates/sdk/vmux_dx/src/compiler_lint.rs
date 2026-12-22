use std::ffi::OsString;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{OperationState, Order};

use crate::Settings;
use crate::debug::jobs::{AcquiredLock, Done, FileBytes, ToolOutput};
use crate::debug::{Complete, Failed, Io, Root, Sequence, Stage};
use crate::execution::Failure;
use crate::repository::Checkout;

mod execution;
pub(crate) mod jobs;
mod setup;

pub(crate) struct CompilerLintPlugin;

impl bevy_app::Plugin for CompilerLintPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((setup::SetupPlugin, execution::ExecutionPlugin))
            .configure_sets(
                Update,
                (Step::Setup, Step::Execute).chain().in_set(Stage::Decide),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Step {
    Setup,
    Execute,
}

#[derive(Component, Clone)]
#[require(crate::debug::Request, Phase)]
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
pub(super) type Requests<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static Run,
        &'static Checkout,
        &'static mut Settings,
        &'static mut Phase,
        &'static mut Sequence,
    ),
    (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
>;

pub(super) type Files<'w, 's, R> = Query<
    'w,
    's,
    (
        &'static FileBytes,
        &'static ChildOf,
        &'static Order,
        &'static OperationState,
    ),
    (With<Io>, With<R>),
>;
type Locks<'w, 's> = Query<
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
>;

type Capacities<'w, 's> = Query<
    'w,
    's,
    (
        &'static ToolOutput,
        &'static ChildOf,
        &'static Order,
        &'static OperationState,
    ),
    (With<Io>, With<CapacitySlot>),
>;

type DirectoryReceipts<'w, 's> = Query<
    'w,
    's,
    (&'static ChildOf, &'static OperationState),
    (With<Io>, With<Directories>, With<Done>),
>;

#[derive(SystemParam)]
pub(super) struct Outputs<'w, 's> {
    pub(super) toolchain: Files<'w, 's, ToolchainFile>,
    pub(super) versions: Files<'w, 's, VersionFile>,
    locks: Locks<'w, 's>,
    capacities: Capacities<'w, 's>,
    directories: DirectoryReceipts<'w, 's>,
}

impl Outputs<'_, '_> {
    pub(super) fn bytes<'a, R: Component>(
        &self,
        files: &'a Files<R>,
        owner: Entity,
    ) -> Option<&'a FileBytes> {
        let mut latest = None;
        for (value, parent, order, state) in files {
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
        self.directories
            .iter()
            .any(|(parent, state)| parent.parent() == owner && *state == OperationState::Succeeded)
    }
}
