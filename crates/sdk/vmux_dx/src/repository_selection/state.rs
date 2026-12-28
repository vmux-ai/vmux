use std::ffi::OsString;
use std::path::PathBuf;

use bevy_ecs::prelude::*;

#[derive(Component)]
pub struct Input {
    pub path: PathBuf,
    pub branch: Option<OsString>,
    pub allow_external: bool,
}

#[derive(Component)]
pub(super) struct Seeded;

#[derive(Component)]
pub(super) struct Directory {
    pub(super) client: bool,
    pub(super) cloud: bool,
    pub(super) external: bool,
}

#[derive(Component)]
pub(super) struct Location(pub(super) Entity);

#[derive(Component)]
pub(super) struct Inspected;

#[derive(Component)]
pub(super) struct Worktree {
    pub(super) branch: Option<OsString>,
    pub(super) cloud: bool,
}

#[derive(Component)]
pub(super) struct Choice(pub(super) Entity);

#[derive(Component)]
pub(super) struct Scanned;

#[derive(Component)]
pub(super) struct Scan {
    pub(super) cloud: bool,
    pub(super) nested: bool,
    pub(super) owner: Entity,
}

#[derive(Component)]
pub(super) struct Listed;

#[derive(Component)]
pub(super) struct Common(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct RootSetting(pub(super) Option<PathBuf>);

#[derive(Component)]
pub(super) struct Normalized;

#[derive(Component)]
pub(super) struct Origin(pub(super) Entity);

#[derive(Component)]
pub(super) struct WorktreesRead;

#[derive(Component)]
pub(super) struct CommonRead;

#[derive(Component)]
pub(super) struct RootRead;

#[derive(Component)]
pub(super) struct Received(pub(super) String);

#[derive(Component)]
pub(super) struct Missing;
