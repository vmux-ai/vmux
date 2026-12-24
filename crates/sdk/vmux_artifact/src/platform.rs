use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(any(target_os = "windows", test))]
mod win32_spec;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait ArtifactPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn is_regular_non_reparse(metadata: &Metadata) -> bool;

    fn create_archive_symlink(target: &Path, link: &Path) -> Result<(), String>;

    fn set_archive_mode(path: &Path, mode: u32) -> Result<(), String>;

    fn verify_same_file(first: &File, second: &File) -> Result<(), String>;

    #[cfg(feature = "jobs")]
    fn make_executable(path: &Path, metadata: &Metadata) -> Result<(), String>;

    fn stage_bin_link(target: &Path, temporary: &Path) -> io::Result<()>;

    fn replace_staged_bin(temporary: &Path, link: &Path) -> io::Result<()>;

    #[cfg(feature = "jobs")]
    fn matches_copied_bin(path: &Path, expected: &Path, metadata: &Metadata) -> bool;
}
