use std::path::Path;

pub(crate) struct DesktopFsIo;

impl DesktopFsIo {
    pub(crate) fn read_to_string(path: &Path) -> std::io::Result<String> {
        std::fs::read_to_string(path)
    }
}
