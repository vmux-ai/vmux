use std::ffi::OsString;
use std::path::Path;
use std::process::Command;

use super::ShellPlatform;

pub(crate) struct Platform;

impl ShellPlatform for Platform {
    fn open_external(url: &str) -> Result<(), String> {
        let status = Command::new("cmd")
            .args(["/C", "start", "", url])
            .status()
            .map_err(|error| format!("failed to launch cmd /C start: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("cmd /C start exited with status {status}"))
        }
    }

    fn reveal_path(path: &Path) -> Result<(), String> {
        let mut arg = OsString::from("/select,");
        arg.push(path.as_os_str());
        let status = Command::new("explorer")
            .arg(arg)
            .status()
            .map_err(|error| format!("failed to launch explorer /select,: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("explorer /select, exited with status {status}"))
        }
    }

    fn trash_path(path: &Path) -> Result<(), String> {
        let script = "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:VMUX_TRASH_PATH; if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
        let status = Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .env("VMUX_TRASH_PATH", path)
            .status()
            .map_err(|error| format!("failed to launch powershell recycle: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("powershell recycle exited with status {status}"))
        }
    }
}
