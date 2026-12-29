use std::fs;
use std::path::{Component as PathComponent, Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use super::Payload;
use super::ci_fs::Location;
use crate::fs_jobs::{CreateDirAll, HardLink, ReadLink};
use crate::platform::SymlinkCreated;
use crate::temporary::Temporary;

#[derive(Component, Clone)]
pub(crate) struct StageFiles {
    pub(crate) destination: Location,
    pub(crate) files: Vec<Location>,
}

impl TryFrom<(StageFiles, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, cancel): (StageFiles, CancelToken)) -> Result<Self, String> {
        let root = job.destination.root.as_path();
        let destination = job.destination.resolve()?;
        let parent = destination.parent().ok_or("Missing cache staging parent")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let temporary =
            Temporary::create(parent, ".vmux-cache-stage").map_err(|error| error.to_string())?;
        for source in &job.files {
            if cancel.is_canceled() {
                return Err("Cache transfer canceled".into());
            }
            if source.root != job.destination.root {
                return Err("Cache staging roots differ".into());
            }
            let from = CacheLeaf::try_from((root, source.relative.as_path()))?.0;
            let to = temporary.path().join(&source.relative);
            CacheLinked::try_from((from.as_path(), to.as_path(), source.relative.as_path()))?;
        }
        if cancel.is_canceled() {
            return Err("Cache transfer canceled".into());
        }
        job.destination.resolve()?;
        if destination.exists() {
            fs::remove_dir_all(&destination).map_err(|error| error.to_string())?;
        }
        fs::rename(temporary.path(), destination).map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
pub(crate) struct RestoreFiles {
    pub(crate) source: Location,
    pub(crate) files: Vec<PathBuf>,
}

impl TryFrom<(RestoreFiles, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, cancel): (RestoreFiles, CancelToken)) -> Result<Self, String> {
        let root = job.source.root.as_path();
        let source = job.source.resolve()?;
        let parent = source.parent().ok_or("Missing cache restoration parent")?;
        let temporary =
            Temporary::create(parent, ".vmux-cache-restore").map_err(|error| error.to_string())?;
        for relative in &job.files {
            if cancel.is_canceled() {
                return Err("Cache transfer canceled".into());
            }
            let source_relative = job.source.relative.join(relative);
            let from = CacheLeaf::try_from((root, source_relative.as_path()))?.0;
            let to = CacheLeaf::try_from((root, relative.as_path()))?.0;
            let staging = temporary.path().join(relative);
            CacheLinked::try_from((from.as_path(), staging.as_path(), relative.as_path()))?;
            fs::create_dir_all(to.parent().ok_or("Missing compiler artifact parent")?)
                .map_err(|error| error.to_string())?;
            CacheLeaf::try_from((root, relative.as_path()))?;
            fs::rename(staging, to).map_err(|error| error.to_string())?;
        }
        Ok(Self(()))
    }
}

struct CacheLeaf(PathBuf);

impl TryFrom<(&Path, &Path)> for CacheLeaf {
    type Error = String;

    fn try_from((root, relative): (&Path, &Path)) -> Result<Self, String> {
        let name = relative.file_name().ok_or("Missing cache filename")?;
        let parent = relative.parent().ok_or("Missing cache file parent")?;
        let parent_dir = if parent.as_os_str().is_empty() {
            root.canonicalize().map_err(|error| error.to_string())?
        } else {
            Location {
                root: root.to_path_buf(),
                relative: parent.into(),
            }
            .resolve()?
        };
        Ok(Self(parent_dir.join(name)))
    }
}

struct CacheLinked;

impl TryFrom<(&Path, &Path, &Path)> for CacheLinked {
    type Error = String;

    fn try_from((source, destination, relative): (&Path, &Path, &Path)) -> Result<Self, String> {
        let metadata = source
            .symlink_metadata()
            .map_err(|error| error.to_string())?;
        CreateDirAll::try_from(
            destination
                .parent()
                .ok_or("Missing staged artifact parent")?
                .to_path_buf(),
        )
        .map_err(|error| error.to_string())?;
        if metadata.file_type().is_symlink() {
            let link = ReadLink::try_from(source.to_path_buf())
                .map_err(|error| error.to_string())?
                .0;
            if link.is_absolute() {
                return Err("Cache symlink target must be relative".into());
            }
            let mut depth = 0isize;
            for component in relative
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .chain(link.components())
            {
                match component {
                    PathComponent::Normal(_) => depth += 1,
                    PathComponent::CurDir => {}
                    PathComponent::ParentDir => {
                        depth -= 1;
                        if depth < 0 {
                            return Err("Cache symlink escapes compiler target".into());
                        }
                    }
                    PathComponent::RootDir | PathComponent::Prefix(_) => {
                        return Err("Cache symlink target must be relative".into());
                    }
                }
            }
            SymlinkCreated::try_from((link.as_ref(), destination))
                .map(|value| value.0)
                .map_err(|error| error.to_string())?;
        } else if metadata.is_file() {
            HardLink::try_from((source.to_path_buf(), destination.to_path_buf()))
                .map_err(|error| error.to_string())?;
        } else {
            return Err("Cache artifact must be a regular file or symbolic link".into());
        }
        Ok(Self)
    }
}
