use std::path::Path;
use std::process::Command;

use objc2_foundation::{NSFileManager, NSString, NSURL};

use super::ShellPlatform;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(url: &str) -> Result<(), String> {
        let status = Command::new("/usr/bin/open")
            .arg(url)
            .status()
            .map_err(|error| format!("failed to launch /usr/bin/open: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("/usr/bin/open exited with status {status}"))
        }
    }

    fn reveal_path(path: &Path) -> Result<(), String> {
        let status = Command::new("/usr/bin/open")
            .arg("-R")
            .arg(path)
            .status()
            .map_err(|error| format!("failed to launch /usr/bin/open -R: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("/usr/bin/open -R exited with status {status}"))
        }
    }

    fn trash_path(path: &Path) -> Result<(), String> {
        let Some(raw) = path.to_str() else {
            return Err("path is not valid UTF-8".to_string());
        };
        let ns_path = NSString::from_str(raw);
        let url = NSURL::fileURLWithPath(&ns_path);
        NSFileManager::defaultManager()
            .trashItemAtURL_resultingItemURL_error(&url, None)
            .map_err(|error| error.localizedDescription().to_string())
    }
}
