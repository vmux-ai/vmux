#[cfg(feature = "jobs")]
use std::fs::Metadata;
use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

pub(crate) trait ArtifactPlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn create_archive_symlink(target: &Path, link: &Path) -> Result<(), String>;

    fn set_archive_mode(path: &Path, mode: u32) -> Result<(), String>;

    fn verify_same_file(first: &File, second: &File) -> Result<(), String>;

    #[cfg(feature = "jobs")]
    fn make_executable(path: &Path, metadata: &Metadata) -> Result<(), String>;

    fn stage_bin_link(target: &Path, temporary: &Path) -> io::Result<()>;

    #[cfg(feature = "jobs")]
    fn matches_copied_bin(path: &Path, expected: &Path, metadata: &Metadata) -> bool;
}
