use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use super::Payload;
use super::ci_fs::Location;
use vmux_dx::fs_jobs::{CreateDirAll, HardLink, ReadLink};
use vmux_dx::temporary::Temporary;

#[derive(Component, Clone)]
pub(crate) struct StageFiles {
    pub(crate) destination: Location,
    pub(crate) files: Vec<Location>,
}

impl TryFrom<(StageFiles, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, cancel): (StageFiles, CancelToken)) -> Result<Self, String> {
        let transfer = CacheTransfer {
            root: job.destination.root.clone(),
            cancel,
        };
        let destination = job.destination.resolve()?;
        let parent = destination.parent().ok_or("Missing cache staging parent")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let temporary =
            Temporary::create(parent, ".vmux-cache-stage").map_err(|error| error.to_string())?;
        for source in &job.files {
            transfer.check()?;
            if source.root != job.destination.root {
                return Err("Cache staging roots differ".into());
            }
            let from = transfer.leaf(&source.relative)?;
            let to = temporary.path().join(&source.relative);
            transfer.link(&from, &to, &source.relative)?;
        }
        transfer.check()?;
        job.destination.resolve()?;
        if destination.exists() {
            std::fs::remove_dir_all(&destination).map_err(|error| error.to_string())?;
        }
        std::fs::rename(temporary.path(), destination).map_err(|error| error.to_string())?;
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
        let transfer = CacheTransfer {
            root: job.source.root.clone(),
            cancel,
        };
        let source = job.source.resolve()?;
        let parent = source.parent().ok_or("Missing cache restoration parent")?;
        let temporary =
            Temporary::create(parent, ".vmux-cache-restore").map_err(|error| error.to_string())?;
        for relative in &job.files {
            transfer.check()?;
            let from = transfer.leaf(&job.source.relative.join(relative))?;
            let to = transfer.leaf(relative)?;
            let staging = temporary.path().join(relative);
            transfer.link(&from, &staging, relative)?;
            std::fs::create_dir_all(to.parent().ok_or("Missing compiler artifact parent")?)
                .map_err(|error| error.to_string())?;
            transfer.leaf(relative)?;
            std::fs::rename(staging, to).map_err(|error| error.to_string())?;
        }
        Ok(Self(()))
    }
}

struct CacheTransfer {
    root: PathBuf,
    cancel: CancelToken,
}

impl CacheTransfer {
    fn check(&self) -> Result<(), String> {
        if self.cancel.is_canceled() {
            return Err("Cache transfer canceled".into());
        }
        Ok(())
    }

    fn leaf(&self, relative: &Path) -> Result<PathBuf, String> {
        let name = relative.file_name().ok_or("Missing cache filename")?;
        let parent = relative.parent().ok_or("Missing cache file parent")?;
        let root = if parent.as_os_str().is_empty() {
            self.root
                .canonicalize()
                .map_err(|error| error.to_string())?
        } else {
            Location {
                root: self.root.clone(),
                relative: parent.into(),
            }
            .resolve()?
        };
        Ok(root.join(name))
    }

    fn link(&self, source: &Path, destination: &Path, relative: &Path) -> Result<(), String> {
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
                    std::path::Component::Normal(_) => depth += 1,
                    std::path::Component::CurDir => {}
                    std::path::Component::ParentDir => {
                        depth -= 1;
                        if depth < 0 {
                            return Err("Cache symlink escapes compiler target".into());
                        }
                    }
                    std::path::Component::RootDir | std::path::Component::Prefix(_) => {
                        return Err("Cache symlink target must be relative".into());
                    }
                }
            }
            vmux_dx::platform::SymlinkCreated::try_from((link.as_ref(), destination))
                .map(|value| value.0)
                .map_err(|error| error.to_string())?;
        } else if metadata.is_file() {
            HardLink::try_from((source.to_path_buf(), destination.to_path_buf()))
                .map_err(|error| error.to_string())?;
        } else {
            return Err("Cache artifact must be a regular file or symbolic link".into());
        }
        Ok(())
    }
}
