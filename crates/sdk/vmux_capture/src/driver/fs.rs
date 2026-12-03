use std::io;
use std::path::Path;

pub(crate) struct CaptureFsIo;

#[allow(dead_code)]
impl CaptureFsIo {
    pub(crate) fn create_dir_all(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn create_dir(path: &Path) -> io::Result<()> {
        std::fs::create_dir(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn rename(source: &Path, target: &Path) -> io::Result<()> {
        std::fs::rename(source, target)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn file_size(path: &Path) -> io::Result<u64> {
        std::fs::metadata(path).map(|metadata| metadata.len())
    }

    #[cfg(feature = "recording")]
    pub(crate) fn remove_file(path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    #[cfg(feature = "recording")]
    pub(crate) fn remove_dir(path: &Path) -> io::Result<()> {
        std::fs::remove_dir(path)
    }
}
