use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use super::ShellPlatform;
use crate::ShellError;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(url: &str) -> Result<(), ShellError> {
        let status = Command::new("cmd")
            .args(["/C", "start", "", url])
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "cmd /C start".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "cmd /C start".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn reveal_path(path: &Path) -> Result<(), ShellError> {
        let mut arg = OsString::from("/select,");
        arg.push(path.as_os_str());
        let status = Command::new("explorer")
            .arg(arg)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "explorer /select,".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "explorer /select,".to_string(),
                status: status.to_string(),
            })
        }
    }

    fn trash_path(path: &Path) -> Result<(), ShellError> {
        let script = "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:VMUX_TRASH_PATH; if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
        let status = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("VMUX_TRASH_PATH", path)
            .status()
            .map_err(|error| ShellError::CommandLaunch {
                program: "powershell recycle".to_string(),
                message: error.to_string(),
            })?;
        if status.success() {
            Ok(())
        } else {
            Err(ShellError::CommandFailed {
                program: "powershell recycle".to_string(),
                status: status.to_string(),
            })
        }
    }
}
