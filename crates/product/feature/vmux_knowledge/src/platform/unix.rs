use std::io;
use std::path::Path;

use super::KnowledgePlatform;

pub(crate) struct Platform;

impl KnowledgePlatform for Platform {
    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool {
        true
    }

    #[cfg(feature = "host")]
    fn create_symlink(original: &Path, link: &Path) -> io::Result<()> {
        std::os::unix::fs::symlink(original, link)
    }
}
