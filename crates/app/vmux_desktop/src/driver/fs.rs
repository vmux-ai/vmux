use std::path::Path;

pub(crate) struct DesktopFsIo;

#[allow(dead_code)]
impl DesktopFsIo {
    pub(crate) fn create_dir_all(path: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(path)
    }

    #[cfg(feature = "tray")]
    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }
}
