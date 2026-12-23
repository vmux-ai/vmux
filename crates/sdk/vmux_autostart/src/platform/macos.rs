use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use vmux_path::AtomicFile;

use super::AutostartPlatform;
use crate::{
    AutostartConfig, AutostartError, AutostartState, LaunchAgentFileName, LaunchAgentPlist,
};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
    fn enable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join("Library/LaunchAgents"))
                .ok_or_else(|| AutostartError::MissingEnvironment {
                    name: "HOME".to_string(),
                })?,
        };
        let file_name = LaunchAgentFileName::try_from(config)?;
        let plist = LaunchAgentPlist::try_from(config)?;
        let path = dir.join(file_name.0);
        AtomicFile::write(&path, plist.0.as_bytes())
            .map_err(|error| AutostartError::from(("write launch agent", error)))?;
        Ok(AutostartState::Enabled)
    }

    fn disable(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join("Library/LaunchAgents"))
                .ok_or_else(|| AutostartError::MissingEnvironment {
                    name: "HOME".to_string(),
                })?,
        };
        let file_name = LaunchAgentFileName::try_from(config)?;
        let path = dir.join(file_name.0);
        match fs::remove_file(&path) {
            Ok(()) => Ok(AutostartState::Disabled),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(AutostartState::Disabled),
            Err(error) => Err(AutostartError::from(("remove launch agent", error))),
        }
    }

    fn query(
        config: &AutostartConfig,
        root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        let dir = match root_override {
            Some(root) => root.to_path_buf(),
            None => env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(|home| PathBuf::from(home).join("Library/LaunchAgents"))
                .ok_or_else(|| AutostartError::MissingEnvironment {
                    name: "HOME".to_string(),
                })?,
        };
        let file_name = LaunchAgentFileName::try_from(config)?;
        let path = dir.join(file_name.0);
        if path.is_file() {
            Ok(AutostartState::Enabled)
        } else {
            Ok(AutostartState::Disabled)
        }
    }
}
