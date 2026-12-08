use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_job::Job;

use super::Location;
use crate::ci::io::IoJob;

#[derive(Clone)]
pub(crate) struct SourceFacts {
    pub(crate) root: PathBuf,
    pub(crate) paths: Vec<PathBuf>,
    pub(crate) target: Option<PathBuf>,
}

impl IoJob for SourceFacts {
    type Data = CapturedSources;
}

impl Job for SourceFacts {
    type Output = Result<CapturedSources, String>;

    fn run(self) -> Self::Output {
        let root = self
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let mut facts = CapturedSources {
            files: Vec::new(),
            directories: BTreeMap::new(),
            entries: Vec::new(),
            links: Vec::new(),
            git_references: Vec::new(),
        };
        let mut directories = BTreeSet::new();
        for relative in &self.paths {
            Self::cancellation()?;
            match Self::file(&root, relative) {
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
            Self::cancellation()?;
            if !root.join(&relative).exists() {
                continue;
            }
            facts.directories.insert(
                relative.to_string_lossy().into_owned(),
                Self::directory(&root, &relative)?,
            );
        }
        if let Some(target) = &self.target {
            facts.entries = Self::entries(&root, target)?;
        }
        facts.git_references = Self::references(&root)?;
        Ok(facts)
    }
}

impl SourceFacts {
    fn cancellation() -> Result<(), String> {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err("CI source capture canceled".into());
        }
        Ok(())
    }

    fn file(
        root: &std::path::Path,
        relative: &std::path::Path,
    ) -> Result<Option<SourceFile>, String> {
        let parent = relative.parent().unwrap_or(std::path::Path::new(""));
        let parent = if parent.as_os_str().is_empty() {
            root.into()
        } else {
            Location {
                root: root.into(),
                relative: parent.into(),
            }
            .resolve()?
        };
        let path = parent.join(relative.file_name().ok_or("Missing CI source filename")?);
        let metadata = match path.symlink_metadata() {
            Ok(value) => value,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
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
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            .map_err(|error| error.to_string())?;
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("CI tracked input changed file type".into());
        }
        let mut hash = Sha256::new();
        let mut buffer = [0; 8192];
        let mut read = 0usize;
        loop {
            Self::cancellation()?;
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
        Ok(Some(SourceFile {
            name: relative
                .to_str()
                .ok_or("CI source path must be UTF-8")?
                .into(),
            hash: format!("{:x}", hash.finalize()),
            mode: metadata.mode(),
            accessed: metadata.atime() as i128 * 1_000_000_000 + metadata.atime_nsec() as i128,
            modified: metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128,
        }))
    }

    fn directory(
        root: &std::path::Path,
        relative: &std::path::Path,
    ) -> Result<SourceDirectory, String> {
        let path = Location {
            root: root.into(),
            relative: relative.into(),
        }
        .resolve()?;
        let metadata = path.metadata().map_err(|error| error.to_string())?;
        let mut children = Vec::new();
        for entry in std::fs::read_dir(&path).map_err(|error| error.to_string())? {
            Self::cancellation()?;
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
        Ok(SourceDirectory {
            accessed: metadata.atime() as i128 * 1_000_000_000 + metadata.atime_nsec() as i128,
            modified: metadata.mtime() as i128 * 1_000_000_000 + metadata.mtime_nsec() as i128,
            children,
        })
    }

    fn entries(
        root: &std::path::Path,
        relative: &std::path::Path,
    ) -> Result<Vec<SourceEntry>, String> {
        let target = Location {
            root: root.into(),
            relative: relative.into(),
        }
        .resolve()?;
        let mut queue = vec![target];
        let mut entries = Vec::new();
        while let Some(path) = queue.pop() {
            Self::cancellation()?;
            if !path.exists() {
                continue;
            }
            Location {
                root: root.into(),
                relative: path
                    .strip_prefix(root)
                    .map_err(|error| error.to_string())?
                    .into(),
            }
            .resolve()?;
            for entry in std::fs::read_dir(&path).map_err(|error| error.to_string())? {
                Self::cancellation()?;
                if entries.len() >= 200_000 {
                    return Err("CI compiler inventory exceeds capture bound".into());
                }
                let entry = entry.map_err(|error| error.to_string())?;
                let kind = entry.file_type().map_err(|error| error.to_string())?;
                let metadata = entry
                    .path()
                    .symlink_metadata()
                    .map_err(|error| error.to_string())?;
                entries.push(SourceEntry {
                    name: entry
                        .path()
                        .strip_prefix(root)
                        .map_err(|error| error.to_string())?
                        .into(),
                    directory: kind.is_dir(),
                    modified: metadata.mtime() as i128 * 1_000_000_000
                        + metadata.mtime_nsec() as i128,
                });
                if kind.is_dir() {
                    queue.push(entry.path());
                }
            }
        }
        Ok(entries)
    }

    fn references(root: &std::path::Path) -> Result<Vec<SourceFile>, String> {
        let git_directory = root.join(".git");
        let mut references = Vec::new();
        if !git_directory.is_dir()
            || git_directory
                .symlink_metadata()
                .map_err(|error| error.to_string())?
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
            if let Some(file) = Self::file(root, &relative)? {
                references.push(file);
            }
        }
        Ok(references)
    }

    fn read_head_file(path: &std::path::Path) -> Option<String> {
        let metadata = path.symlink_metadata().ok()?;
        if metadata.file_type().is_symlink() || !metadata.is_file() || metadata.len() > 4096 {
            return None;
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()?;
        let opened = file.metadata().ok()?;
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
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) files: Vec<SourceFile>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) directories: BTreeMap<String, SourceDirectory>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) entries: Vec<SourceEntry>,
    pub(crate) links: Vec<String>,
    #[allow(unknown_lints, vmux_ecs_ownership)]
    pub(crate) git_references: Vec<SourceFile>,
}

#[derive(Clone)]
pub(crate) struct SourceEntry {
    pub(crate) name: PathBuf,
    pub(crate) directory: bool,
    pub(crate) modified: i128,
}

#[derive(Clone)]
pub(crate) struct SourceFile {
    pub(crate) name: String,
    pub(crate) hash: String,
    pub(crate) mode: u32,
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
}

#[derive(Clone)]
pub(crate) struct SourceDirectory {
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
    pub(crate) children: Vec<DirectoryChild>,
}

#[derive(Clone)]
pub(crate) struct DirectoryChild {
    pub(crate) name: String,
    pub(crate) file: bool,
    pub(crate) directory: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_head_file_ignores_fifo_and_symlink_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("HEAD");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        assert_eq!(SourceFacts::read_head_file(&fifo), None);

        let real = dir.path().join("real-head");
        std::fs::write(&real, "ref: refs/heads/main\n").unwrap();
        let link = dir.path().join("link-head");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert_eq!(SourceFacts::read_head_file(&link), None);
        assert_eq!(
            SourceFacts::read_head_file(&real).as_deref(),
            Some("ref: refs/heads/main\n")
        );
    }
}
