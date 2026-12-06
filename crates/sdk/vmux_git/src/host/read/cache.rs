use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_path::PathIdentity;

use crate::event::GitRepositorySnapshot;

use super::super::job_runner::RepositoryOutput;
use super::RepositoryDiscovery;
use super::identity::{RepositoryRequestIdentity, SourceIdentity};

pub(super) const REPOSITORY_READ_CAPACITY: usize = 128;

#[derive(Component)]
pub(super) struct RepositoryRead {
    pub(super) source: SourceIdentity,
    pub(super) started: Instant,
}

pub(super) struct RepositoryReadCheck<'a>(pub(super) &'a RepositoryRead);

impl RepositoryReadCheck<'_> {
    pub(super) fn accepts(
        &self,
        identity: &RepositoryRequestIdentity,
        discovery: &RepositoryDiscovery,
    ) -> bool {
        self.0.started >= identity.accepted
            && self.0.source == discovery.source
            && self.0.source.valid()
    }
}

#[derive(Component)]
pub(super) struct RepositoryAlias {
    pub(super) requested: PathBuf,
    pub(super) source: SourceIdentity,
    pub(super) read: Entity,
    pub(super) touched: Instant,
}

impl RepositoryAlias {
    pub(super) const CAPACITY: usize = REPOSITORY_READ_CAPACITY * 4;
}

#[derive(SystemParam)]
pub(in crate::host) struct Repositories<'w, 's> {
    aliases: Query<'w, 's, &'static RepositoryAlias>,
    reads: Query<'w, 's, (&'static RepositoryRead, &'static RepositoryOutput)>,
}

impl Repositories<'_, '_> {
    pub(in crate::host) fn cached(&self, path: &Path) -> Option<GitRepositorySnapshot> {
        let requested = PathIdentity::lexical(path).into_path_buf();
        let mut latest = None;
        for alias in &self.aliases {
            if alias.requested != requested || !alias.source.matches(path) {
                continue;
            }
            let Ok((read, output)) = self.reads.get(alias.read) else {
                continue;
            };
            if !read.source.valid() {
                continue;
            }
            let Ok(summary) = &output.0 else {
                continue;
            };
            if latest.is_none_or(|(started, _)| read.started > started) {
                latest = Some((read.started, summary));
            }
        }
        for (read, output) in &self.reads {
            if !read.source.matches(path) {
                continue;
            }
            let Ok(summary) = &output.0 else {
                continue;
            };
            if latest.is_none_or(|(started, _)| read.started > started) {
                latest = Some((read.started, summary));
            }
        }
        let mut snapshot = latest?.1.snapshot.clone();
        snapshot.path = path.to_string_lossy().into_owned();
        Some(snapshot)
    }
}
