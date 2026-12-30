use std::fs::{DirEntry, FileType, Metadata, ReadDir};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use bevy_ecs::prelude::Component;
use vmux_api::media::MediaKind;

#[derive(Component, Clone)]
pub(crate) struct Home {
    pub raw: PathBuf,
    pub canonical: PathBuf,
}

impl Home {
    pub(crate) fn read() -> Result<Self, String> {
        let raw = vmux_path::UserHome::current()
            .map(PathBuf::from)
            .ok_or("HOME is unavailable")?;
        let canonical = raw.canonicalize().map_err(|error| error.to_string())?;
        Ok(Self { raw, canonical })
    }
}

pub(crate) struct FileFacts {
    pub requested: PathBuf,
    pub canonical: Option<PathBuf>,
    pub metadata: Option<Metadata>,
}

impl FileFacts {
    pub(crate) fn read(requested: PathBuf) -> Self {
        let canonical = requested.canonicalize().ok();
        let metadata = canonical.as_ref().and_then(|path| path.metadata().ok());
        Self {
            requested,
            canonical,
            metadata,
        }
    }

    pub(crate) fn mime(path: &Path) -> String {
        MediaKind::attachment_mime(&path.to_string_lossy()).to_string()
    }
}

pub(crate) struct Directory {
    pub path: PathBuf,
    entries: Mutex<ReadDir>,
}

impl From<(PathBuf, ReadDir)> for Directory {
    fn from((path, entries): (PathBuf, ReadDir)) -> Self {
        Self {
            path,
            entries: Mutex::new(entries),
        }
    }
}

impl TryFrom<(&Directory, usize)> for DirectoryBatch {
    type Error = String;

    fn try_from((directory, limit): (&Directory, usize)) -> Result<Self, Self::Error> {
        let mut directory = directory
            .entries
            .lock()
            .map_err(|error| error.to_string())?;
        let mut entries = Vec::new();
        let mut ended = false;
        for _ in 0..limit {
            let Some(entry) = directory.next() else {
                ended = true;
                break;
            };
            if let Ok(entry) = entry {
                entries.push(EntryFacts::from(entry));
            }
        }
        Ok(DirectoryBatch { entries, ended })
    }
}

pub(crate) struct DirectoryBatch {
    pub entries: Vec<EntryFacts>,
    pub ended: bool,
}

pub(crate) struct EntryFacts {
    pub path: PathBuf,
    pub name: String,
    pub file_type: Option<FileType>,
}

impl From<DirEntry> for EntryFacts {
    fn from(entry: DirEntry) -> Self {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let file_type = entry.file_type().ok();
        Self {
            path,
            name,
            file_type,
        }
    }
}
