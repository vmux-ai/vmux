use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use vmux_path::AtomicFile;

use super::AutostartPlatform;
use crate::{AutostartConfig, AutostartState, DesktopEntry, DesktopFileName};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
    fn enable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(|xdg| PathBuf::from(xdg).join("autostart"))
                .or_else(|| {
                    env::var_os("HOME")
                        .filter(|value| !value.is_empty())
                        .map(|home| PathBuf::from(home).join(".config/autostart"))
                })
                .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set".to_string())?,
        };
        let file_name = DesktopFileName::try_from(config).map_err(|error| error.to_string())?;
        let entry = DesktopEntry::try_from(config).map_err(|error| error.to_string())?;
        let path = dir.join(file_name.0);
        AtomicFile::write(&path, entry.0.as_bytes()).map_err(|error| error.to_string())?;
        Ok(AutostartState::Enabled)
    }

    fn disable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(|xdg| PathBuf::from(xdg).join("autostart"))
                .or_else(|| {
                    env::var_os("HOME")
                        .filter(|value| !value.is_empty())
                        .map(|home| PathBuf::from(home).join(".config/autostart"))
                })
                .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set".to_string())?,
        };
        let file_name = DesktopFileName::try_from(config).map_err(|error| error.to_string())?;
        let path = dir.join(file_name.0);
        match fs::remove_file(&path) {
            Ok(()) => Ok(AutostartState::Disabled),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
            Err(error) => Err(error.to_string()),
        }
    }

    fn query(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("XDG_CONFIG_HOME")
                .filter(|value| !value.is_empty())
                .map(|xdg| PathBuf::from(xdg).join("autostart"))
                .or_else(|| {
                    env::var_os("HOME")
                        .filter(|value| !value.is_empty())
                        .map(|home| PathBuf::from(home).join(".config/autostart"))
                })
                .ok_or_else(|| "neither XDG_CONFIG_HOME nor HOME is set".to_string())?,
        };
        let file_name = DesktopFileName::try_from(config).map_err(|error| error.to_string())?;
        let path = dir.join(file_name.0);
        if path.is_file() {
            Ok(AutostartState::Enabled)
        } else {
            Ok(AutostartState::Disabled)
        }
    }
}
