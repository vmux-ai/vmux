use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use super::ArtifactPlatform;

pub(crate) struct Host;

impl ArtifactPlatform for Host {
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    fn is_regular_non_reparse(metadata: &Metadata) -> bool {
        let kind = metadata.file_type();
        kind.is_file() && !kind.is_symlink()
    }

    fn create_archive_symlink(target: &Path, link: &Path) -> Result<(), String> {
        std::os::unix::fs::symlink(target, link).map_err(|error| error.to_string())
    }

    fn set_archive_mode(path: &Path, mode: u32) -> Result<(), String> {
        vmux_path::SecurePath::set_mode(path, mode & 0o777).map_err(|error| error.to_string())
    }

    fn verify_same_file(first: &File, second: &File) -> Result<(), String> {
        let first = first.metadata().map_err(|error| error.to_string())?;
        let second = second.metadata().map_err(|error| error.to_string())?;
        if first.dev() != second.dev() || first.ino() != second.ino() {
            return Err("archive file changed during extraction".to_string());
        }
        Ok(())
    }

    #[cfg(feature = "jobs")]
    fn make_executable(path: &Path, _metadata: &Metadata) -> Result<(), String> {
        vmux_path::SecurePath::set_mode(path, 0o755).map_err(|error| error.to_string())
    }

    fn stage_bin_link(target: &Path, temporary: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(target, temporary)
    }

    fn replace_staged_bin(temporary: &Path, link: &Path) -> io::Result<()> {
        std::fs::rename(temporary, link)
    }

    #[cfg(feature = "jobs")]
    fn matches_copied_bin(_path: &Path, _expected: &Path, _metadata: &Metadata) -> bool {
        false
    }
}
