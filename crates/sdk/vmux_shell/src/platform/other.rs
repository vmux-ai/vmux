use std::path::Path;

use super::ShellPlatform;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(_url: &str) -> Result<(), String> {
        Err("open_external is not supported on this platform".to_string())
    }

    fn reveal_path(_path: &Path) -> Result<(), String> {
        Err("reveal_path is not supported on this platform".to_string())
    }

    fn trash_path(_path: &Path) -> Result<(), String> {
        Err("trash_path is not supported on this platform".to_string())
    }
}
