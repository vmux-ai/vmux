use std::fs::OpenOptions;
use std::io;
use std::path::Path;

use super::KnowledgePlatform;

pub(crate) struct Platform;

impl KnowledgePlatform for Platform {
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn apply_import_read_flags(_options: &mut OpenOptions) {}

    fn apply_privacy(_path: &Path, _mode: u32) -> io::Result<()> {
        Ok(())
    }

    #[cfg(feature = "host")]
    fn supports_symlinks() -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn create_symlink(_original: &Path, _link: &Path) -> io::Result<()> {
        Ok(())
    }
}
