use std::fs::OpenOptions;
use std::io::{self, Read};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands as WorldCommands;
use vmux_ecs::Cwd;

use super::{
    CanonicalRoot, DirectorySymlink, MAX_STORE_BYTES, PathSymlinkStatus, ProjectStoreFile,
    RelativeRootPath, RootMatch,
};
use crate::filesystem::{FileSet, FileWake, QueuedAliases, QueuedRead, QueuedWrite};
use crate::windows_path::{
    CREATE_NO_WINDOW, ERROR_PRIVILEGE_NOT_HELD, FILE_FLAG_OPEN_REPARSE_POINT, WindowsJunctionArgs,
    WindowsNormalizedPath, WindowsReparseAttributes, WindowsReparseStatus, WindowsRootMatch,
    WindowsRootStrip,
};
use crate::{AliasRequest, Error, LoadCompleted, LoadRequest, Root, StoreSet, WriteTaskRequest};

pub(crate) struct WindowsProjectPlatformPlugin;

impl Plugin for WindowsProjectPlatformPlugin {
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

impl From<&Path> for PathSymlinkStatus {
    fn from(path: &Path) -> Self {
        Self(std::fs::symlink_metadata(path).is_ok_and(|metadata| {
            let status = WindowsReparseStatus::from(WindowsReparseAttributes {
                file_attributes: metadata.file_attributes(),
                reparse_tag: None,
            });
            metadata.file_type().is_symlink() || status.is_reparse_point
        }))
    }
}

impl TryFrom<&Path> for ProjectStoreFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let meta = std::fs::symlink_metadata(path)?;
        let meta_status = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: meta.file_attributes(),
            reparse_tag: None,
        });
        if meta.file_type().is_symlink()
            || meta_status.is_reparse_point
            || !meta.file_type().is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let opened = file.metadata()?;
        let opened_status = WindowsReparseStatus::from(WindowsReparseAttributes {
            file_attributes: opened.file_attributes(),
            reparse_tag: None,
        });
        if opened.file_type().is_symlink()
            || opened_status.is_reparse_point
            || !opened.file_type().is_file()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "project store path must be a regular file",
            ));
        }
        if opened.len() > MAX_STORE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "project store file exceeds maximum size",
            ));
        }
        let mut bytes = Vec::new();
        file.by_ref()
            .take(MAX_STORE_BYTES + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_STORE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "project store file exceeds maximum size",
            ));
        }
        String::from_utf8(bytes)
            .map(Self)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

impl TryFrom<(&Path, &Path)> for DirectorySymlink {
    type Error = Error;

    fn try_from((original, link): (&Path, &Path)) -> Result<Self, Self::Error> {
        let original_text = original.to_string_lossy();
        let link_text = link.to_string_lossy();
        let normalized_original =
            WindowsNormalizedPath::try_from(original_text.as_ref()).map_err(Error::Unavailable)?;
        let normalized_link =
            WindowsNormalizedPath::try_from(link_text.as_ref()).map_err(Error::Unavailable)?;
        match std::os::windows::fs::symlink_dir(
            &normalized_original.display,
            &normalized_link.display,
        ) {
            Ok(()) => Ok(Self),
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    || error.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD) =>
            {
                let args = WindowsJunctionArgs::try_from((
                    normalized_original.display.as_str(),
                    normalized_link.display.as_str(),
                ))
                .map_err(Error::Unavailable)?;
                let status = Command::new("cmd.exe")
                    .args(&args.0)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .map_err(|err| Error::Unavailable(err.to_string()))?;
                if status.success() {
                    Ok(Self)
                } else {
                    Err(Error::Unavailable(format!(
                        "directory junction creation failed with status {status}"
                    )))
                }
            }
            Err(error) => Err(Error::Unavailable(error.to_string())),
        }
    }
}

impl From<&Path> for CanonicalRoot {
    fn from(path: &Path) -> Self {
        let resolved = PathBuf::from(vmux_path::PathIdentity::resolve(path));
        let text = resolved.to_string_lossy();
        let normalized = WindowsNormalizedPath::try_from(text.as_ref())
            .map(|normalized| PathBuf::from(normalized.display))
            .unwrap_or(resolved);
        Self(normalized)
    }
}

impl From<(&Path, &Path)> for RootMatch {
    fn from((left, right): (&Path, &Path)) -> Self {
        let lhs = left.to_string_lossy();
        let rhs = right.to_string_lossy();
        Self(WindowsRootMatch::from((lhs.as_ref(), rhs.as_ref())).0)
    }
}

impl From<(&Path, &Path)> for RelativeRootPath {
    fn from((root, path): (&Path, &Path)) -> Self {
        let root_text = root.to_string_lossy();
        let path_text = path.to_string_lossy();
        Self(WindowsRootStrip::from((root_text.as_ref(), path_text.as_ref())).0)
    }
}
