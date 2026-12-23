use std::path::Path;
use std::process::Command;

use objc2_foundation::{NSFileManager, NSString, NSURL};

use super::ShellPlatform;
use crate::ShellError;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(url: &str) -> Result<(), ShellError> {
        let status = Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "/usr/bin/open".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "/usr/bin/open".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn reveal_path(path: &Path) -> Result<(), ShellError> {
        let status = Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "/usr/bin/open -R".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "/usr/bin/open -R".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn trash_path(path: &Path) -> Result<(), ShellError> {
        let Some(raw) = path.to_str() else {
            return Err(ShellError::NonUtf8Path);
        };
        let ns_path = NSString::from_str(raw);
        let url = NSURL::fileURLWithPath(&ns_path);
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| ShellError::Platform {
                operation: "trash_path".to_string(),
                message: error.localizedDescription().to_string(),
            })
    }
}
