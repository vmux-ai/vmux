use std::path::PathBuf;
use std::time::Instant;

use bevy_ecs::prelude::*;

use super::identity::SourceIdentity;

pub(super) const REPOSITORY_READ_CAPACITY: usize = 128;

#[derive(Component)]
pub(in crate::host) struct RepositoryRead {
    pub(in crate::host) source: SourceIdentity,
    pub(in crate::host) started: Instant,
}

#[derive(Component)]
pub(in crate::host) struct RepositoryAlias {
    pub(in crate::host) requested: PathBuf,
    pub(in crate::host) source: SourceIdentity,
    pub(in crate::host) read: Entity,
    pub(super) touched: Instant,
}

impl RepositoryAlias {
    pub(super) const CAPACITY: usize = REPOSITORY_READ_CAPACITY * 4;
}
