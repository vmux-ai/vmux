use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

#[cfg(feature = "ui")]
use vmux_api::FileDirEntry;

use crate::core::repository::GitError;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

const MAX_GIT_POINTER_BYTES: u64 = 64 * 1024;

#[derive(Clone, Copy)]
pub(crate) struct PlatformQuery(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct ConfiguredCommand(pub(crate) ());

pub(crate) struct GitExecutable(pub(crate) OsString);

#[cfg(feature = "ui")]
pub(crate) struct GhExecutable(pub(crate) OsString);

#[derive(Clone, Copy)]
pub(crate) struct MetadataIdentity(pub(crate) (u64, u64));

#[derive(Clone, Copy)]
pub(crate) struct FileIdentity(pub(crate) Option<(u64, u64)>);

#[derive(Clone, Copy)]
pub(crate) struct MetadataMarker(pub(crate) (u64, u64, u64, i64, i64));

#[derive(Clone, Copy)]
pub(super) struct WorktreeFileLocked(pub(super) ());

#[derive(Clone, Copy)]
pub(crate) struct WorktreeFileUnlocked(pub(crate) ());

#[derive(Clone, Copy)]
pub(crate) struct ExclusiveLockAttempt(pub(crate) bool);

pub(crate) struct FileDescriptorId(pub(crate) Option<String>);

#[derive(Clone, Copy)]
pub(crate) struct RegularReadFlags(pub(crate) ());

pub(crate) struct PlatformPathBytes(pub(crate) Vec<u8>);

pub(crate) struct PlatformPath(pub(crate) PathBuf);

pub(crate) struct IndexPathSpec(pub(crate) OsString);

#[derive(Clone, Copy)]
pub(crate) struct ExclusiveRename(pub(crate) ());

#[cfg(feature = "ui")]
pub(crate) struct DirectoryEntries(pub(crate) Vec<FileDirEntry>);

#[cfg(feature = "ui")]
impl From<&Path> for DirectoryEntries {
    fn from(path: &Path) -> Self {
        let Ok(read) = fs::read_dir(path) else {
            return Self(Vec::new());
        };
        let mut entries = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            let is_dir = entry
                .file_type()
                .map(|kind| {
                    kind.is_dir()
                        || kind.is_symlink()
                            && fs::metadata(&path)
                                .map(|metadata| metadata.is_dir())
                                .unwrap_or(false)
                })
                .unwrap_or(false);
            entries.push(FileDirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: path.to_string_lossy().into_owned(),
                is_dir,
            });
        }
        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Self(entries)
    }
}

pub(crate) struct StagingDir(pub(crate) tempfile::TempDir);

impl TryFrom<&Path> for StagingDir {
    type Error = String;

    fn try_from(parent: &Path) -> Result<Self, Self::Error> {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        tempfile::Builder::new()
            .prefix(".vmux-project-")
            .tempdir_in(parent)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

pub(crate) struct OpenedWorktreeLock(pub(crate) File);

impl TryFrom<&Path> for OpenedWorktreeLock {
    type Error = GitError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|error| GitError(format!("failed to open worktree lock: {error}")))?;
        let _ = WorktreeFileLocked::try_from(&file)?;
        Ok(Self(file))
    }
}

pub(crate) struct RegularFileBytes(pub(crate) Result<Vec<u8>, u64>);

impl TryFrom<(&Path, u64)> for RegularFileBytes {
    type Error = GitError;

    fn try_from((absolute, max_bytes): (&Path, u64)) -> Result<Self, Self::Error> {
        let metadata = fs::symlink_metadata(absolute)
            .map_err(|error| GitError(format!("failed to inspect diff file: {error}")))?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(GitError("branch diff only reads regular files".to_string()));
        }
        if metadata.len() > max_bytes {
            return Ok(Self(Err(metadata.len())));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadFlags::from(&mut options);
        let mut file = options
            .open(absolute)
            .map_err(|error| GitError(format!("failed to open diff file: {error}")))?;
        let opened = file
            .metadata()
            .map_err(|error| GitError(format!("failed to inspect opened diff file: {error}")))?;
        if !opened.file_type().is_file() {
            return Err(GitError("branch diff only reads regular files".to_string()));
        }
        if opened.len() > max_bytes {
            return Ok(Self(Err(opened.len())));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        Read::by_ref(&mut file)
            .take(max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| GitError(format!("failed to read diff file: {error}")))?;
        if bytes.len() as u64 > max_bytes {
            return Ok(Self(Err(bytes.len() as u64)));
        }
        Ok(Self(Ok(bytes)))
    }
}

pub(crate) struct GitDirPath(pub(crate) Option<PathBuf>);

impl From<&Path> for GitDirPath {
    fn from(dir: &Path) -> Self {
        for base in dir.ancestors() {
            let dot = base.join(".git");
            let Ok(meta) = fs::symlink_metadata(&dot) else {
                continue;
            };
            if meta.is_dir() {
                return Self(Some(dot));
            }
            if !meta.is_file() {
                continue;
            }
            let Ok(RegularFileBytes(Ok(bytes))) =
                RegularFileBytes::try_from((dot.as_path(), MAX_GIT_POINTER_BYTES))
            else {
                return Self(None);
            };
            let Ok(text) = String::from_utf8(bytes) else {
                return Self(None);
            };
            let Some(named) = text.lines().find_map(|line| line.strip_prefix("gitdir:")) else {
                return Self(None);
            };
            let named = PathBuf::from(named.trim());
            if named.is_absolute() {
                return Self(Some(named));
            }
            return Self(Some(base.join(named)));
        }
        Self(None)
    }
}

pub(crate) struct CommonDirPath(pub(crate) PathBuf);

impl From<&Path> for CommonDirPath {
    fn from(git_dir: &Path) -> Self {
        let Ok(RegularFileBytes(Ok(bytes))) = RegularFileBytes::try_from((
            git_dir.join("commondir").as_path(),
            MAX_GIT_POINTER_BYTES,
        )) else {
            return Self(git_dir.to_path_buf());
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return Self(git_dir.to_path_buf());
        };
        let named = PathBuf::from(text.trim());
        if named.is_absolute() {
            return Self(named);
        }
        let joined = git_dir.join(named);
        Self(fs::canonicalize(&joined).unwrap_or(joined))
    }
}

pub(crate) struct HeadBranchName(pub(crate) Option<String>);

impl From<&Path> for HeadBranchName {
    fn from(git_dir: &Path) -> Self {
        let path = git_dir.join("HEAD");
        if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
            return Self(None);
        }
        let Ok(RegularFileBytes(Ok(bytes))) =
            RegularFileBytes::try_from((path.as_path(), MAX_GIT_POINTER_BYTES))
        else {
            return Self(None);
        };
        let Ok(head) = String::from_utf8(bytes) else {
            return Self(None);
        };
        let Some(named) = head.trim().strip_prefix("ref: refs/heads/") else {
            return Self(None);
        };
        Self((!named.is_empty()).then(|| named.to_string()))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SeparatedDiffSpool(pub(crate) ());

impl TryFrom<&mut File> for SeparatedDiffSpool {
    type Error = GitError;

    fn try_from(output: &mut File) -> Result<Self, Self::Error> {
        let len = output
            .metadata()
            .map_err(|error| GitError(format!("failed to inspect diff spool: {error}")))?
            .len();
        let mut last = *b"\n";
        if len > 0 {
            output
                .seek(SeekFrom::End(-1))
                .and_then(|_| output.read_exact(&mut last))
                .map_err(|error| {
                    GitError(format!("failed to inspect diff spool ending: {error}"))
                })?;
        }
        output
            .seek(SeekFrom::End(0))
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        if last[0] != b'\n' {
            output
                .write_all(b"\n")
                .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        }
        Ok(Self(()))
    }
}

pub(crate) struct DiffSpoolAppend<'a, F> {
    pub(crate) file: &'a mut File,
    pub(crate) limit: usize,
    pub(crate) produce: F,
}

#[derive(Clone, Copy)]
pub(crate) struct AppendedDiffSpool(pub(crate) ());

impl<F> TryFrom<DiffSpoolAppend<'_, F>> for AppendedDiffSpool
where
    F: FnOnce(usize) -> Result<Vec<u8>, GitError>,
{
    type Error = GitError;

    fn try_from(input: DiffSpoolAppend<'_, F>) -> Result<Self, Self::Error> {
        let existing = input.file.metadata().map(|meta| meta.len()).unwrap_or(0);
        if existing > input.limit as u64 {
            return Err(GitError("git command output exceeded 32 MiB".to_string()));
        }
        let remaining = input.limit.saturating_sub(existing as usize);
        let stdout = (input.produce)(remaining)?;
        input
            .file
            .seek(SeekFrom::End(0))
            .and_then(|_| input.file.write_all(&stdout))
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))?;
        Ok(Self(()))
    }
}
