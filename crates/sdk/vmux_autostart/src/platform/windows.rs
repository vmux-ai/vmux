use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use vmux_path::AtomicFile;

use super::AutostartPlatform;
use crate::{AutostartConfig, AutostartState, WindowsRunEntry};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
    fn enable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let entry = WindowsRunEntry::try_from(config).map_err(|error| error.to_string())?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            let content = format!(
                "{}={}={}\n",
                entry.key_path, entry.value_name, entry.command
            );
            AtomicFile::write(&path, content.as_bytes()).map_err(|error| error.to_string())?;
            return Ok(AutostartState::Enabled);
        }
        let output = Command::new("reg.exe")
            .args([
                "add",
                &entry.key_path,
                "/v",
                &entry.value_name,
                "/t",
                "REG_SZ",
                "/d",
                &entry.command,
                "/f",
            ])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(AutostartState::Enabled)
        } else {
            Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
        }
    }

    fn disable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let entry = WindowsRunEntry::try_from(config).map_err(|error| error.to_string())?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            return match fs::remove_file(&path) {
                Ok(()) => Ok(AutostartState::Disabled),
                Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
                Err(error) => Err(error.to_string()),
            };
        }
        let output = Command::new("reg.exe")
            .args(["delete", &entry.key_path, "/v", &entry.value_name, "/f"])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(AutostartState::Disabled)
        } else {
            let query = Command::new("reg.exe")
                .args(["query", &entry.key_path, "/v", &entry.value_name])
                .output()
                .map_err(|error| error.to_string())?;
            if !query.status.success() {
                Ok(AutostartState::Disabled)
            } else {
                Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
            }
        }
    }

    fn query(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let entry = WindowsRunEntry::try_from(config).map_err(|error| error.to_string())?;
        if let Some(root) = root_override {
            let path = root.join(format!("{}.reg.txt", entry.value_name));
            return if path.is_file() {
                Ok(AutostartState::Enabled)
            } else {
                Ok(AutostartState::Disabled)
            };
        }
        let output = Command::new("reg.exe")
            .args(["query", &entry.key_path, "/v", &entry.value_name])
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(AutostartState::Enabled)
        } else {
            Ok(AutostartState::Disabled)
        }
    }
}
