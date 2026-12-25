use std::path::{Path, PathBuf};

use vmux_job::CancelToken;

use crate::platform::{AccountPlatform, Host};
use crate::{DirectoryObservation, WriteFailure};

pub(crate) struct LocalAccountStorage<'a>(pub(crate) &'a Path);

impl LocalAccountStorage<'_> {
    const MAX_NAME: u64 = 8192;

    pub(crate) fn ensure_root(&self) -> Result<(), String> {
        std::fs::create_dir_all(self.0).map_err(|error| error.to_string())
    }

    pub(crate) fn observe_profile_directories(
        &self,
        cancel: &CancelToken,
    ) -> Result<Vec<DirectoryObservation>, String> {
        let mut directories = Vec::new();
        let entries = match std::fs::read_dir(self.0.join("profiles")) {
            Ok(entries) => Some(entries),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        for entry in entries.into_iter().flatten() {
            if cancel.is_canceled() {
                return Err("account IO canceled".into());
            }
            let entry = entry.map_err(|error| error.to_string())?;
            if !entry
                .file_type()
                .map_err(|error| error.to_string())?
                .is_dir()
            {
                continue;
            }
            if directories.len() >= 4096 {
                return Err("profile directory count exceeds limit".into());
            }
            let Ok(id) = entry.file_name().into_string() else {
                continue;
            };
            if id.starts_with('.') || vmux_profile::Profile::named(&id).id() != id {
                continue;
            }
            let name = Self::read_display_name(&entry.path().join("display_name"))?;
            directories.push(DirectoryObservation { id, name });
        }
        Ok(directories)
    }

    fn read_display_name(path: &Path) -> Result<Option<String>, String> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) => {
                if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > Self::MAX_NAME {
                    return Err("invalid legacy profile name file".into());
                }
                let mut options = std::fs::OpenOptions::new();
                options.read(true);
                Host::apply_regular_read_flags(&mut options);
                match options.open(path) {
                    Ok(file) => {
                        let opened = file.metadata().map_err(|error| error.to_string())?;
                        if !opened.file_type().is_file() || opened.len() > Self::MAX_NAME {
                            return Err("invalid legacy profile name file".into());
                        }
                        let mut bytes = Vec::with_capacity(opened.len() as usize);
                        std::io::Read::read_to_end(
                            &mut std::io::Read::take(file, Self::MAX_NAME + 1),
                            &mut bytes,
                        )
                        .map_err(|error| error.to_string())?;
                        if bytes.len() as u64 > Self::MAX_NAME {
                            return Err("invalid legacy profile name file".into());
                        }
                        Ok(Some(
                            String::from_utf8(bytes).map_err(|error| error.to_string())?,
                        ))
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }
}

pub(crate) struct ProfileDirectoryCreator<'a>(pub(crate) &'a Path);

impl ProfileDirectoryCreator<'_> {
    pub(crate) fn prepare(
        &self,
        dir_id: Option<&str>,
        exclusive: bool,
        cancel: &CancelToken,
    ) -> Result<PreparedProfileDirectory, WriteFailure> {
        let Some(id) = dir_id else {
            return Ok(PreparedProfileDirectory { created: None });
        };
        let valid = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !valid {
            return Err(WriteFailure::Storage(
                "invalid profile directory identity".into(),
            ));
        }
        if cancel.is_canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        let root = self.0.join("profiles");
        std::fs::create_dir_all(&root).map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let path = root.join(id);
        match std::fs::create_dir(&path) {
            Ok(()) => Ok(PreparedProfileDirectory {
                created: Some(path),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && !exclusive => {
                let meta = path
                    .symlink_metadata()
                    .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    Ok(PreparedProfileDirectory { created: None })
                } else {
                    Err(WriteFailure::Storage("invalid profile directory".into()))
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(WriteFailure::Conflict)
            }
            Err(error) => Err(WriteFailure::Storage(error.to_string())),
        }
    }
}

pub(crate) struct PreparedProfileDirectory {
    pub(crate) created: Option<PathBuf>,
}

impl Drop for PreparedProfileDirectory {
    fn drop(&mut self) {
        if let Some(path) = &self.created {
            let _ = std::fs::remove_dir(path);
        }
    }
}
