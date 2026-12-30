use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, PoisonError, Weak};

use vmux_job::CancelToken;

use super::PathReceipt;
use super::directory::{NativeDirectory, OwnedDirectory};
use crate::platform::{
    DirectoryLocation, ExclusiveRenameAt, LinkTargetAt, OpenedDirectory, ScopedSourcePath,
};

pub(super) struct LinkPaths {
    pub(super) source: PathBuf,
    pub(super) target: PathBuf,
    boundary: Option<PathBuf>,
}

impl TryFrom<(PathBuf, PathBuf, Option<PathBuf>)> for LinkPaths {
    type Error = String;

    fn try_from(
        (source, target, boundary): (PathBuf, PathBuf, Option<PathBuf>),
    ) -> Result<Self, Self::Error> {
        if !source.is_absolute() || !target.is_absolute() {
            return Err("link paths must be absolute".into());
        }
        let source = if let Some(root) = &boundary {
            ScopedSourcePath::try_from((source.as_path(), root.as_path()))?.0
        } else {
            PathBuf::from(vmux_path::PathIdentity::resolve(source))
        };
        Ok(Self {
            source,
            target: PathBuf::from(vmux_path::PathIdentity::lexical(target)),
            boundary,
        })
    }
}

impl TryFrom<&LinkPaths> for OsString {
    type Error = String;

    fn try_from(paths: &LinkPaths) -> Result<Self, Self::Error> {
        paths
            .target
            .file_name()
            .map(OsStr::to_os_string)
            .ok_or_else(|| "link target has no filename".into())
    }
}

impl TryFrom<(&LinkPaths, bool, &PathReceipt, &CancelToken)> for NativeDirectory {
    type Error = io::Error;

    fn try_from(
        (paths, create, receipt, cancel): (&LinkPaths, bool, &PathReceipt, &CancelToken),
    ) -> io::Result<Self> {
        let parent = paths
            .target
            .parent()
            .ok_or_else(|| io::Error::other("link target has no parent"))?;
        let root = paths.boundary.as_deref().unwrap_or(Path::new("/"));
        let relative = parent
            .strip_prefix(root)
            .map_err(|_| io::Error::other("link target is outside the copied data root"))?;
        let mut directory = Self {
            file: Arc::new(OpenedDirectory::try_from(root)?.0),
        };
        let scoped = paths.boundary.is_some();
        for (depth, part) in relative.components().enumerate() {
            if depth >= 128 {
                return Err(io::Error::other("link parent depth exceeds128"));
            }
            let Component::Normal(name) = part else {
                if part == Component::CurDir {
                    continue;
                }
                return Err(io::Error::other("link parent escapes its root"));
            };
            directory = match Self::try_from((&directory, name, scoped)) {
                Ok(child) => child,
                Err(error) if error.kind() == ErrorKind::NotFound && create => {
                    let mut staged = OwnedDirectory::try_from((receipt, directory.clone()))?;
                    match ExclusiveRenameAt::try_from((
                        &*staged.parent.file,
                        staged.name.as_os_str(),
                        &*directory.file,
                        name,
                    )) {
                        Ok(_) => {
                            staged.private = false;
                            let child = staged.directory.clone();
                            let owned = OwnedDirectory {
                                parent: directory.clone(),
                                name: name.to_os_string(),
                                directory: child.clone(),
                                private: false,
                                cleanup: Weak::new(),
                            };
                            receipt
                                .0
                                .lock()
                                .unwrap_or_else(PoisonError::into_inner)
                                .directories
                                .push(owned);
                            child
                        }
                        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                            Self::try_from((&directory, name, scoped))?
                        }
                        Err(error) => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            };
            if cancel.is_canceled() {
                return Err(io::Error::other("link parent creation canceled"));
            }
        }
        Ok(directory)
    }
}

pub(super) struct LinkMatch<'a> {
    pub(super) directory: &'a NativeDirectory,
    pub(super) name: &'a OsStr,
    pub(super) original_parent: &'a NativeDirectory,
    pub(super) source: &'a Path,
}

impl TryFrom<LinkMatch<'_>> for bool {
    type Error = String;

    fn try_from(check: LinkMatch<'_>) -> Result<Self, Self::Error> {
        let link = match LinkTargetAt::try_from((&*check.directory.file, check.name)) {
            Ok(link) => link.0,
            Err(error) if error.kind() == ErrorKind::InvalidInput => return Ok(false),
            Err(error) => return Err(error.to_string()),
        };
        let resolved = if link.is_absolute() {
            link
        } else {
            DirectoryLocation::try_from(&*check.original_parent.file)
                .map_err(|error| error.to_string())?
                .0
                .join(link)
        };
        Ok(vmux_path::PathIdentity::resolve(resolved)
            == vmux_path::PathIdentity::resolve(check.source))
    }
}

pub(super) struct RelativeLink<'a> {
    pub(super) from: &'a Path,
    pub(super) to: &'a Path,
}

impl From<RelativeLink<'_>> for PathBuf {
    fn from(link: RelativeLink<'_>) -> Self {
        let left: Vec<_> = link.from.components().collect();
        let right: Vec<_> = link.to.components().collect();
        let mut shared = 0;
        while shared < left.len() && shared < right.len() && left[shared] == right[shared] {
            shared += 1;
        }
        let mut result = PathBuf::new();
        for _ in shared..left.len() {
            result.push("..");
        }
        for part in &right[shared..] {
            result.push(part.as_os_str());
        }
        result
    }
}
