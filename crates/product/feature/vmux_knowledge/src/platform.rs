use std::fs::OpenOptions;
use std::io;
use std::path::Path;

#[cfg(not(unix))]
mod fallback;
#[cfg(unix)]
mod unix;

#[cfg(not(unix))]
pub(crate) type Host = fallback::Platform;
#[cfg(unix)]
pub(crate) type Host = unix::Platform;

pub(crate) trait KnowledgePlatform {
    fn apply_regular_read_flags(options: &mut OpenOptions);

    fn apply_import_read_flags(options: &mut OpenOptions);

    fn apply_privacy(path: &Path, mode: u32) -> io::Result<()>;

    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool;

    #[cfg(feature = "host")]
    fn create_symlink(original: &Path, link: &Path) -> io::Result<()>;
}
