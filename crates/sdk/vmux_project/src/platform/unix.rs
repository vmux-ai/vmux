use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands as WorldCommands;
use vmux_ecs::Cwd;

use super::{
    CanonicalRoot, DirectorySymlink, MAX_STORE_BYTES, PathSymlinkStatus, ProjectStoreFile,
    RelativeRootPath, RootMatch,
};
use crate::filesystem::{FileSet, FileWake, QueuedAliases, QueuedRead, QueuedWrite};
use crate::{AliasRequest, Error, LoadCompleted, LoadRequest, Root, StoreSet, WriteTaskRequest};

pub(crate) struct UnixProjectPlatformPlugin;

impl Plugin for UnixProjectPlatformPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, queue_reads.after(StoreSet::Load).before(FileSet))
            .add_systems(Update, queue_writes.after(StoreSet::Write).before(FileSet))
            .add_systems(Update, queue_aliases.after(StoreSet::Write).before(FileSet));
    }
}

fn queue_reads(
    mut requests: MessageReader<LoadRequest>,
    roots: Query<(Entity, &Root)>,
    wake: Option<Res<FileWake>>,
    mut completed: MessageWriter<LoadCompleted>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|(_, root)| root.0 == request.ticket.directory)
        {
            continue;
        }
        let directory = CanonicalRoot::from(request.ticket.directory.as_path()).0;
        if roots.iter().any(|(owner, root)| {
            owner != request.ticket.owner
                && RootMatch::from((
                    CanonicalRoot::from(root.0.as_path()).0.as_path(),
                    directory.as_path(),
                ))
                .0
        }) {
            completed.write(LoadCompleted {
                ticket: request.ticket.clone(),
                result: Err(Error::Duplicate),
            });
            if let Some(wake) = wake.as_deref() {
                wake.0.wake_by_ref();
            }
            continue;
        }
        commands.spawn((
            Cwd(directory),
            QueuedRead {
                ticket: request.ticket.clone(),
            },
        ));
    }
}

fn queue_writes(
    mut requests: MessageReader<WriteTaskRequest>,
    roots: Query<&Root>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            continue;
        }
        let directory = CanonicalRoot::from(request.ticket.directory.as_path()).0;
        commands.spawn((
            Cwd(directory),
            QueuedWrite {
                ticket: request.ticket.clone(),
                snapshot: request.snapshot.clone(),
            },
        ));
    }
}

fn queue_aliases(
    mut requests: MessageReader<AliasRequest>,
    roots: Query<&Root>,
    mut commands: WorldCommands,
) {
    for request in requests.read() {
        if !roots
            .get(request.ticket.owner)
            .is_ok_and(|root| root.0 == request.ticket.directory)
        {
            continue;
        }
        let root = CanonicalRoot::from(request.ticket.directory.as_path()).0;
        commands.spawn((
            Cwd(root),
            QueuedAliases {
                ticket: request.ticket.clone(),
                directory: request.directory.clone(),
            },
        ));
    }
}

impl TryFrom<&Path> for ProjectStoreFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        vmux_path::BoundedFile::read_regular_to_string(path, MAX_STORE_BYTES).map(Self)
    }
}

impl From<&Path> for CanonicalRoot {
    fn from(path: &Path) -> Self {
        Self(PathBuf::from(vmux_path::PathIdentity::resolve(path)))
    }
}

impl From<(&Path, &Path)> for RootMatch {
    fn from((left, right): (&Path, &Path)) -> Self {
        Self(left == right)
    }
}

impl From<(&Path, &Path)> for RelativeRootPath {
    fn from((root, path): (&Path, &Path)) -> Self {
        Self(path.strip_prefix(root).ok().map(Path::to_path_buf))
    }
}

impl From<&Path> for PathSymlinkStatus {
    fn from(path: &Path) -> Self {
        Self(fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_symlink()))
    }
}

impl TryFrom<(&Path, &Path)> for DirectorySymlink {
    type Error = Error;

    fn try_from((original, link): (&Path, &Path)) -> Result<Self, Self::Error> {
        symlink(original, link)
            .map(|()| Self)
            .map_err(|error| Error::Unavailable(error.to_string()))
    }
}
