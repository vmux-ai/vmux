use std::io;
use std::path::Path;

use super::KnowledgePlatform;

pub(crate) struct Platform;

impl KnowledgePlatform for Platform {
    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn create_symlink(_original: &Path, _link: &Path) -> io::Result<()> {
        Ok(())
    }
}
