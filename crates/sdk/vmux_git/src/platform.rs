use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::io;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(feature = "desktop")]
use bevy_app::App;
#[cfg(feature = "host")]
use vmux_api::FileDirEntry;

use crate::core::repository::GitError;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod fallback;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

const MAX_GIT_POINTER_BYTES: u64 = 64 * 1024;

pub(crate) trait GitPlatform {
    fn configure_command(command: &mut Command);

    fn git_executable() -> OsString;

    fn gh_executable() -> OsString;

    fn metadata_identity(metadata: &Metadata) -> (u64, u64);

    fn metadata_marker(metadata: &Metadata) -> (u64, u64, u64, i64, i64);

    fn lock_worktree_file(file: &File) -> Result<(), GitError>;

    fn unlock_worktree_file(file: &File);

    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn path_bytes(path: &Path) -> Vec<u8>;

    fn path_from_bytes(bytes: &[u8]) -> PathBuf;

    fn index_path_spec(target: &Path) -> OsString;

    #[cfg(feature = "host")]
    fn rename_exclusive(source: &Path, destination: &Path) -> io::Result<()>;

    #[cfg(feature = "desktop")]
    fn register_desktop_page(app: &mut App);

    #[cfg(feature = "host")]
    fn source_metadata(path: &Path) -> Option<(u64, u64)> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self::metadata_identity(&metadata))
    }

    #[cfg(feature = "host")]
    fn source_marker(path: &Path) -> Option<(u64, u64, u64, i64, i64)> {
        let metadata = fs::metadata(path).ok()?;
        Some(Self::metadata_marker(&metadata))
    }

    #[cfg(feature = "host")]
    fn read_dir_entries(path: &Path) -> Vec<FileDirEntry> {
        let Ok(read) = fs::read_dir(path) else {
            return Vec::new();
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
        entries
    }

    #[cfg(feature = "host")]
    fn create_staging_dir(parent: &Path) -> Result<tempfile::TempDir, String> {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        tempfile::Builder::new()
            .prefix(".vmux-project-")
            .tempdir_in(parent)
            .map_err(|error| error.to_string())
    }

    fn open_worktree_lock(path: &Path) -> Result<File, GitError> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(path)
            .map_err(|error| GitError(format!("failed to open worktree lock: {error}")))?;
        Self::lock_worktree_file(&file)?;
        Ok(file)
    }

    fn read_regular_file(
        absolute: &Path,
        max_bytes: u64,
    ) -> Result<Result<Vec<u8>, u64>, GitError> {
        let metadata = fs::symlink_metadata(absolute)
            .map_err(|error| GitError(format!("failed to inspect diff file: {error}")))?;
        if metadata.file_type().is_symlink() || !metadata.file_type().is_file() {
            return Err(GitError("branch diff only reads regular files".to_string()));
        }
        if metadata.len() > max_bytes {
            return Ok(Err(metadata.len()));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_regular_read_flags(&mut options);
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
            return Ok(Err(opened.len()));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        Read::by_ref(&mut file)
            .take(max_bytes + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| GitError(format!("failed to read diff file: {error}")))?;
        if bytes.len() as u64 > max_bytes {
            return Ok(Err(bytes.len() as u64));
        }
        Ok(Ok(bytes))
    }

    fn git_dir_of(dir: &Path) -> Option<PathBuf> {
        for base in dir.ancestors() {
            let dot = base.join(".git");
            let Ok(meta) = fs::symlink_metadata(&dot) else {
                continue;
            };
            if meta.is_dir() {
                return Some(dot);
            }
            if !meta.is_file() {
                continue;
            }
            let bytes = Self::read_regular_file(&dot, MAX_GIT_POINTER_BYTES)
                .ok()?
                .ok()?;
            let text = String::from_utf8(bytes).ok()?;
            let named = text.lines().find_map(|line| line.strip_prefix("gitdir:"))?;
            let named = PathBuf::from(named.trim());
            if named.is_absolute() {
                return Some(named);
            }
            return Some(base.join(named));
        }
        None
    }

    fn common_dir_of(git_dir: &Path) -> PathBuf {
        let Ok(Ok(bytes)) =
            Self::read_regular_file(&git_dir.join("commondir"), MAX_GIT_POINTER_BYTES)
        else {
            return git_dir.to_path_buf();
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return git_dir.to_path_buf();
        };
        let named = PathBuf::from(text.trim());
        if named.is_absolute() {
            return named;
        }
        let joined = git_dir.join(named);
        fs::canonicalize(&joined).unwrap_or(joined)
    }

    fn branch_in(git_dir: &Path) -> Option<String> {
        let path = git_dir.join("HEAD");
        if !fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file()) {
            return None;
        }
        let bytes = Self::read_regular_file(&path, MAX_GIT_POINTER_BYTES)
            .ok()?
            .ok()?;
        let head = String::from_utf8(bytes).ok()?;
        let named = head.trim().strip_prefix("ref: refs/heads/")?;
        (!named.is_empty()).then(|| named.to_string())
    }

    fn separate_diff_spool(output: &mut File) -> Result<(), GitError> {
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
        Ok(())
    }

    fn append_diff_spool(
        file: &mut File,
        limit: usize,
        produce: impl FnOnce(usize) -> Result<Vec<u8>, GitError>,
    ) -> Result<(), GitError> {
        let existing = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        if existing > limit as u64 {
            return Err(GitError("git command output exceeded 32 MiB".to_string()));
        }
        let remaining = limit.saturating_sub(existing as usize);
        let stdout = produce(remaining)?;
        file.seek(SeekFrom::End(0))
            .and_then(|_| file.write_all(&stdout))
            .map_err(|error| GitError(format!("failed to append diff spool: {error}")))
    }
}
