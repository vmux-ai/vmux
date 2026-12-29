use std::fs::File;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_tool::io::LocalFs;
use vmux_tool::storage::LegacyToolsMigration;

use super::{ConfigFile, ServerOverride};

#[derive(Component)]
pub(crate) struct McpConfigLoaded(pub(crate) ConfigFile);

#[derive(Component)]
pub(crate) struct McpConfigWritten;

pub(crate) struct McpConfigStore {
    config_dir: PathBuf,
}

impl McpConfigStore {
    pub(crate) fn at(config_dir: &Path) -> Self {
        Self {
            config_dir: config_dir.to_path_buf(),
        }
    }

    pub(crate) fn read(&self) -> Result<ConfigFile, String> {
        LegacyToolsMigration(&self.config_dir)
            .migrate()
            .map_err(|error| error.to_string())?;
        let path = self.config_dir.join("mcp.ron");
        match LocalFs(&path).read_to_string() {
            Ok(source) => ConfigFile::parse(&source).map_err(|error| error.to_string()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(ConfigFile::default()),
            Err(error) => Err(error.to_string()),
        }
    }

    #[cfg(test)]
    pub(crate) fn write(&self, config: &ConfigFile) -> Result<(), String> {
        let _lock = self.lock()?;
        let encoded = String::try_from(config)?;
        vmux_path::AtomicFile::write(self.config_dir.join("mcp.ron"), encoded.as_bytes())
            .map_err(|error| error.to_string())
    }

    pub(crate) fn update_entry(
        &self,
        id: &str,
        entry: Option<ServerOverride>,
    ) -> Result<(), String> {
        let _lock = self.lock()?;
        let mut config = self.read()?;
        match entry {
            Some(entry) => {
                config.servers.insert(id.to_string(), entry);
            }
            None => {
                config.servers.remove(id);
            }
        }
        let encoded = String::try_from(&config)?;
        vmux_path::AtomicFile::write(self.config_dir.join("mcp.ron"), encoded.as_bytes())
            .map_err(|error| error.to_string())
    }

    fn lock(&self) -> Result<File, String> {
        let file = vmux_path::FileLock::open_regular(self.config_dir.join(".mcp.ron.lock"))
            .map_err(|error| error.to_string())?;
        vmux_path::FileLock::lock_exclusive(&file).map_err(|error| error.to_string())?;
        Ok(file)
    }
}
