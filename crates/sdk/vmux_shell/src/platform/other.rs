use std::path::Path;

use super::ShellPlatform;
use crate::ShellError;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(_url: &str) -> Result<(), ShellError> {
        Err(ShellError::UnsupportedPlatform {
            operation: "open_external".to_string(),
        })
    }

    fn reveal_path(_path: &Path) -> Result<(), ShellError> {
        Err(ShellError::UnsupportedPlatform {
            operation: "reveal_path".to_string(),
        })
    }

    fn trash_path(_path: &Path) -> Result<(), ShellError> {
        Err(ShellError::UnsupportedPlatform {
            operation: "trash_path".to_string(),
        })
    }
}
