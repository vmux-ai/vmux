use std::ffi::OsString;

use bevy_ecs::prelude::*;

use crate::debug::Work;

#[derive(Component, Clone)]
#[require(Work, Phase)]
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
