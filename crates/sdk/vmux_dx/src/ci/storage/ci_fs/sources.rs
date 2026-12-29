use std::collections::{BTreeMap, BTreeSet};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_job::CancelToken;

use super::super::Payload;
use super::Location;
use crate::fs_jobs::{ReadDir, ReadSymlinkMetadata};

#[derive(Component, Clone)]
pub(crate) struct SourceFacts {
    pub(crate) root: PathBuf,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) target: Option<PathBuf>,
}

#[derive(Clone)]
pub(crate) struct SourceSnapshot {
    pub(crate) files: Vec<SourceFile>,
    pub(crate) directories: BTreeMap<String, SourceDirectory>,
    pub(crate) entries: Vec<SourceEntry>,
    pub(crate) links: Vec<String>,
    pub(crate) git_references: Vec<SourceFile>,
}

impl TryFrom<(SourceFacts, CancelToken)> for Payload<SourceSnapshot> {
    type Error = String;

    fn try_from((job, cancel): (SourceFacts, CancelToken)) -> Result<Self, String> {
        let root = job.root.canonicalize().map_err(|error| error.to_string())?;
        let file_capture = SourceFileCapture {
            root: root.clone(),
            cancel: cancel.clone(),
        };
        let tree_capture = SourceTreeCapture {
            root: root.clone(),
            cancel,
        };
        let git_capture = GitReferenceCapture { root: root.clone() };
        let mut facts = SourceSnapshot {
            files: Vec::new(),
            directories: BTreeMap::new(),
            entries: Vec::new(),
            links: Vec::new(),
            git_references: Vec::new(),
        };
        let mut directories = BTreeSet::new();
        for relative in &job.paths {
            file_capture.check_canceled()?;
            match file_capture.capture(relative) {
                Ok(Some(file)) => facts.files.push(file),
                Ok(None) => {
                    if root
                        .join(relative)
                        .symlink_metadata()
                        .is_ok_and(|metadata| metadata.file_type().is_symlink())
                    {
                        facts.links.push(relative.to_string_lossy().into_owned());
                    }
                }
                Err(error) => return Err(error),
            }
            let mut parent = relative.parent();
            while let Some(path) = parent {
                if path.as_os_str().is_empty() {
                    break;
                }
                directories.insert(path.to_owned());
                parent = path.parent();
            }
        }
        facts
            .files
            .sort_by(|left, right| left.name.cmp(&right.name));
        for relative in directories {
            file_capture.check_canceled()?;
            if !root.join(&relative).exists() {
                continue;
            }
            facts.directories.insert(
                relative.to_string_lossy().into_owned(),
                tree_capture.directory(&relative)?,
            );
        }
        if let Some(target) = &job.target {
            facts.entries = tree_capture.entries(target)?;
        }
        facts.git_references = git_capture.references(&file_capture)?;
        Ok(Self(facts))
    }
}

struct SourceFileCapture {
    root: PathBuf,
    cancel: CancelToken,
}

impl SourceFileCapture {
    fn check_canceled(&self) -> Result<(), String> {
        if self.cancel.is_canceled() {
            return Err("CI source capture canceled".into());
        }
        Ok(())
    }

    fn capture(&self, relative: &Path) -> Result<Option<SourceFile>, String> {
        let parent = relative.parent().unwrap_or(Path::new(""));
        let parent = if parent.as_os_str().is_empty() {
            self.root.clone()
        } else {
            Location {
                root: self.root.clone(),
                relative: parent.into(),
            }
            .resolve()?
        };
        let path = parent.join(relative.file_name().ok_or("Missing CI source filename")?);
        let metadata = match path.symlink_metadata() {
            Ok(value) => value,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if metadata.file_type().is_symlink() {
            return Ok(None);
        }
        if !metadata.is_file() {
            return Err("CI tracked input is not a regular file".into());
        }
        if metadata.len() > 256 * 1024 * 1024 {
            return Err("CI tracked file exceeds 256 MiB".into());
        }
        let (mut file, opened_metadata) =
            crate::platform::OpenedReadNofollowNonblockWithMetadata::try_from(path.as_ref())
                .map(|value| value.0)
                .map_err(|error| error.to_string())?;
        if !opened_metadata.is_file() {
            return Err("CI tracked input changed file type".into());
        }
        let mut hash = Sha256::new();
        let mut buffer = [0; 8192];
        let mut read = 0usize;
        loop {
            self.check_canceled()?;
            let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
            if count == 0 {
                break;
            }
            read += count;
            if read > 256 * 1024 * 1024 {
                return Err("CI file exceeded capture bound".into());
            }
            hash.update(&buffer[..count]);
        }
        let (mode, accessed, modified) = crate::platform::FileSourceStats::from(&metadata).0;
        Ok(Some(SourceFile {
            name: relative
                .to_str()
                .ok_or("CI source path must be UTF-8")?
                .into(),
            hash: format!("{:x}", hash.finalize()),
            mode,
            accessed,
            modified,
        }))
    }
}

struct SourceTreeCapture {
    root: PathBuf,
    cancel: CancelToken,
}

impl SourceTreeCapture {
    fn directory(&self, relative: &Path) -> Result<SourceDirectory, String> {
        let path = Location {
            root: self.root.clone(),
            relative: relative.into(),
        }
        .resolve()?;
        let metadata = path.metadata().map_err(|error| error.to_string())?;
        let mut children = Vec::new();
        for entry in ReadDir::try_from(path)
            .map_err(|error| error.to_string())?
            .0
        {
            if self.cancel.is_canceled() {
                return Err("CI source capture canceled".into());
            }
            if children.len() >= 100_000 {
                return Err("CI directory exceeds capture bound".into());
            }
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            children.push(DirectoryChild {
                name: relative
                    .join(entry.file_name())
                    .to_str()
                    .ok_or("CI directory path must be UTF-8")?
                    .into(),
                file: kind.is_file(),
                directory: kind.is_dir(),
            });
        }
        let (_, accessed, modified) = crate::platform::FileSourceStats::from(&metadata).0;
        Ok(SourceDirectory {
            accessed,
            modified,
            children,
        })
    }

    fn entries(&self, relative: &Path) -> Result<Vec<SourceEntry>, String> {
        let target = Location {
            root: self.root.clone(),
            relative: relative.into(),
        }
        .resolve()?;
        let mut queue = vec![target];
        let mut entries = Vec::new();
        while let Some(path) = queue.pop() {
            if self.cancel.is_canceled() {
                return Err("CI source capture canceled".into());
            }
            if !path.exists() {
                continue;
            }
            Location {
                root: self.root.clone(),
                relative: path
                    .strip_prefix(&self.root)
                    .map_err(|error| error.to_string())?
                    .into(),
            }
            .resolve()?;
            for entry in ReadDir::try_from(path)
                .map_err(|error| error.to_string())?
                .0
            {
                if self.cancel.is_canceled() {
                    return Err("CI source capture canceled".into());
                }
                if entries.len() >= 200_000 {
                    return Err("CI compiler inventory exceeds capture bound".into());
                }
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                let metadata = entry
                    .path()
                    .symlink_metadata()
                    .map_err(|error| error.to_string())?;
                let (_, _, modified) = crate::platform::FileSourceStats::from(&metadata).0;
                entries.push(SourceEntry {
                    name: entry
                        .path()
                        .strip_prefix(&self.root)
                        .map_err(|error| error.to_string())?
                        .into(),
                    directory: kind.is_dir(),
                    modified,
                });
                if kind.is_dir() {
                    queue.push(entry.path());
                }
            }
        }
        Ok(entries)
    }
}

struct GitReferenceCapture {
    root: PathBuf,
}

impl GitReferenceCapture {
    fn references(&self, file_capture: &SourceFileCapture) -> Result<Vec<SourceFile>, String> {
        let git_directory = self.root.join(".git");
        let mut references = Vec::new();
        if !git_directory.is_dir()
            || ReadSymlinkMetadata::try_from(git_directory.clone())
                .map_err(|error| error.to_string())?
                .0
                .file_type()
                .is_symlink()
        {
            return Ok(references);
        }
        let mut names = vec![PathBuf::from(".git/HEAD"), PathBuf::from(".git/logs/HEAD")];
        if let Some(head) = Self::read_head_file(&git_directory.join("HEAD"))
            && let Some(reference) = head.trim().strip_prefix("ref: ")
            && reference.starts_with("refs/")
            && !reference.contains("..")
        {
            names.push(PathBuf::from(".git").join(reference));
        }
        for relative in names {
            if let Some(file) = file_capture.capture(&relative)? {
                references.push(file);
            }
        }
        Ok(references)
    }

    fn read_head_file(path: &Path) -> Option<String> {
        let metadata = path.symlink_metadata().ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > 4096 {
            return None;
        }
        let (file, opened) =
            crate::platform::OpenedReadNofollowNonblockWithMetadata::try_from(path)
                .map(|value| value.0)
                .ok()?;
        if !opened.is_file() || opened.len() > 4096 {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(4097).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 4096 {
            return None;
        }
        String::from_utf8(bytes).ok()
    }
}

#[derive(Component, Clone)]
pub(crate) struct CapturedSources {
    pub(crate) files: Vec<SourceFile>,
    pub(crate) directories: BTreeMap<String, SourceDirectory>,
    pub(crate) entries: Vec<SourceEntry>,
    pub(crate) links: Vec<String>,
    pub(crate) git_references: Vec<SourceFile>,
}

impl From<SourceSnapshot> for CapturedSources {
    fn from(snapshot: SourceSnapshot) -> Self {
        Self {
            files: snapshot.files,
            directories: snapshot.directories,
            entries: snapshot.entries,
            links: snapshot.links,
            git_references: snapshot.git_references,
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SourceEntry {
    pub(crate) name: PathBuf,
    pub(crate) directory: bool,
    pub(crate) modified: i128,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SourceFile {
    pub(crate) name: String,
    pub(crate) hash: String,
    pub(crate) mode: u32,
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct SourceDirectory {
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
    pub(crate) children: Vec<DirectoryChild>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct DirectoryChild {
    pub(crate) name: String,
    pub(crate) file: bool,
    pub(crate) directory: bool,
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn read_head_file_ignores_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("HEAD");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(GitReferenceCapture::read_head_file(&fifo), None);

        let real = dir.path().join("real-head");
        fs::write(&real, "ref: refs/heads/main\n").unwrap();
        let link = dir.path().join("link-head");
        symlink(&real, &link).unwrap();
        assert_eq!(GitReferenceCapture::read_head_file(&link), None);
        assert_eq!(
            GitReferenceCapture::read_head_file(&real).as_deref(),
            Some("ref: refs/heads/main\n")
        );
    }
}
