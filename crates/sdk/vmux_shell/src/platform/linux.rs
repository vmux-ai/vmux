use std::path::Path;
use std::process::Command;

use super::ShellPlatform;
use crate::ShellError;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(url: &str) -> Result<(), ShellError> {
        let status = Command::new("xdg-open")
            .arg(url)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "xdg-open".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "xdg-open".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn reveal_path(path: &Path) -> Result<(), ShellError> {
        let absolute = if path.is_absolute() {
            path.to_path_buf()
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(path))
                .unwrap_or_else(|_| path.to_path_buf())
        };
        if let Ok(file_url) = url::Url::from_file_path(&absolute) {
            let uri_arg = format!("array:string:{file_url}");
            let dbus_ok = Command::new("dbus-send")
                .args([
                    "--session",
                    "--dest=org.freedesktop.FileManager1",
                    "--type=method_call",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &uri_arg,
                    "string:",
                ])
                .status()
                .is_ok_and(|status| status.success());
            if dbus_ok {
                return Ok(());
            }
        }
        let target = if absolute.is_dir() {
            absolute.as_path()
        } else {
            absolute.parent().unwrap_or(absolute.as_path())
        };
        let status = Command::new("xdg-open")
            .arg(target)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "xdg-open".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "xdg-open".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn trash_path(path: &Path) -> Result<(), ShellError> {
        let status = Command::new("gio")
            .arg("trash")
            .arg("--")
            .arg(path)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "gio trash".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "gio trash".to_string(),
                status: status.to_string(),
            })
        }
    }
}
