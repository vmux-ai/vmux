use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use vmux_job::CancelToken;

use crate::platform::RegularReadFlags;
use crate::{DirectoryObservation, WriteFailure};

pub(crate) struct LocalAccountStorage<'a>(pub(crate) &'a Path, pub(crate) &'a CancelToken);

impl LocalAccountStorage<'_> {
    const MAX_NAME: u64 = 8192;
}

impl TryFrom<&LocalAccountStorage<'_>> for () {
    type Error = String;

    fn try_from(storage: &LocalAccountStorage<'_>) -> Result<Self, Self::Error> {
        fs::create_dir_all(storage.0).map_err(|error| error.to_string())
    }
}

impl TryFrom<LocalAccountStorage<'_>> for Vec<DirectoryObservation> {
    type Error = String;

    fn try_from(storage: LocalAccountStorage<'_>) -> Result<Self, Self::Error> {
        let mut directories = Self::new();
        let entries = match fs::read_dir(storage.0.join("profiles")) {
            Ok(entries) => Some(entries),
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        for entry in entries.into_iter().flatten() {
            if storage.1.is_canceled() {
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
            let name_path = entry.path().join("display_name");
            let name = match fs::symlink_metadata(&name_path) {
                Ok(meta) => {
                    if !meta.is_file()
                        || meta.file_type().is_symlink()
                        || meta.len() > LocalAccountStorage::MAX_NAME
                    {
                        return Err("invalid legacy profile name file".into());
                    }
                    let mut options = OpenOptions::new();
                    options.read(true);
                    let _ = RegularReadFlags::from(&mut options);
                    match options.open(&name_path) {
                        Ok(file) => {
                            let opened = file.metadata().map_err(|error| error.to_string())?;
                            if !opened.file_type().is_file()
                                || opened.len() > LocalAccountStorage::MAX_NAME
                            {
                                return Err("invalid legacy profile name file".into());
                            }
                            let mut bytes = Vec::with_capacity(opened.len() as usize);
                            Read::read_to_end(
                                &mut Read::take(file, LocalAccountStorage::MAX_NAME + 1),
                                &mut bytes,
                            )
                            .map_err(|error| error.to_string())?;
                            if bytes.len() as u64 > LocalAccountStorage::MAX_NAME {
                                return Err("invalid legacy profile name file".into());
                            }
                            Some(String::from_utf8(bytes).map_err(|error| error.to_string())?)
                        }
                        Err(error) if error.kind() == ErrorKind::NotFound => None,
                        Err(error) => return Err(error.to_string()),
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => return Err(error.to_string()),
            };
            directories.push(DirectoryObservation { id, name });
        }
        Ok(directories)
    }
}

pub(crate) struct PreparedProfileDirectory {
    pub(crate) created: Option<PathBuf>,
}

impl TryFrom<(&Path, Option<&str>, bool, &CancelToken)> for PreparedProfileDirectory {
    type Error = WriteFailure;

    fn try_from(
        (base, dir_id, exclusive, cancel): (&Path, Option<&str>, bool, &CancelToken),
    ) -> Result<Self, Self::Error> {
        let Some(id) = dir_id else {
            return Ok(Self { created: None });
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
        let root = base.join("profiles");
        fs::create_dir_all(&root).map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let path = root.join(id);
        match fs::create_dir(&path) {
            Ok(()) => Ok(Self {
                created: Some(path),
            }),
            Err(error) if error.kind() == ErrorKind::AlreadyExists && !exclusive => {
                let meta = path
                    .symlink_metadata()
                    .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                if meta.is_dir() && !meta.file_type().is_symlink() {
                    Ok(Self { created: None })
                } else {
                    Err(WriteFailure::Storage("invalid profile directory".into()))
                }
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => Err(WriteFailure::Conflict),
            Err(error) => Err(WriteFailure::Storage(error.to_string())),
        }
    }
}

impl Drop for PreparedProfileDirectory {
    fn drop(&mut self) {
        if let Some(path) = &self.created {
            let _ = fs::remove_dir(path);
        }
    }
}
