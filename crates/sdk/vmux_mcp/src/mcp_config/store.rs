use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_path::BoundedFile;
use vmux_tool::storage::{LegacyToolsMigration, MAX_CONFIG_READ_BYTES, Migrated};

use super::{ConfigFile, ServerOverride};

#[derive(Component)]
pub(crate) struct McpConfigLoaded(pub(crate) ConfigFile);

#[derive(Component)]
pub(crate) struct McpConfigWritten;

pub(crate) struct McpConfigStore {
    config_dir: PathBuf,
}

impl From<&Path> for McpConfigStore {
    fn from(config_dir: &Path) -> Self {
        Self {
            config_dir: config_dir.to_path_buf(),
        }
    }
}

impl TryFrom<&McpConfigStore> for ConfigFile {
    type Error = String;

    fn try_from(store: &McpConfigStore) -> Result<Self, Self::Error> {
        Migrated::try_from(&LegacyToolsMigration(&store.config_dir))
            .map_err(|error| error.to_string())?;
        let path = store.config_dir.join("mcp.ron");
        match BoundedFile::read_regular_to_string(&path, MAX_CONFIG_READ_BYTES) {
            Ok(source) => ConfigFile::try_from(source.as_str()).map_err(|error| error.to_string()),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(ConfigFile::default()),
            Err(error) => Err(error.to_string()),
        }
    }
}

impl TryFrom<(&McpConfigStore, &str, Option<ServerOverride>)> for McpConfigWritten {
    type Error = String;

    fn try_from(
        (store, id, entry): (&McpConfigStore, &str, Option<ServerOverride>),
    ) -> Result<Self, Self::Error> {
        let lock = vmux_path::FileLock::open_regular(store.config_dir.join(".mcp.ron.lock"))
            .map_err(|error| error.to_string())?;
        vmux_path::FileLock::lock_exclusive(&lock).map_err(|error| error.to_string())?;
        let mut config = ConfigFile::try_from(store)?;
        match entry {
            Some(entry) => {
                config.servers.insert(id.to_string(), entry);
            }
            None => {
                config.servers.remove(id);
            }
        }
        let encoded = String::try_from(&config)?;
        vmux_path::AtomicFile::write(store.config_dir.join("mcp.ron"), encoded.as_bytes())
            .map_err(|error| error.to_string())?;
        Ok(Self)
    }
}

#[cfg(test)]
impl McpConfigStore {
    pub(crate) fn write(&self, config: &ConfigFile) -> Result<(), String> {
        let lock = vmux_path::FileLock::open_regular(self.config_dir.join(".mcp.ron.lock"))
            .map_err(|error| error.to_string())?;
        vmux_path::FileLock::lock_exclusive(&lock).map_err(|error| error.to_string())?;
        let encoded = String::try_from(config)?;
        vmux_path::AtomicFile::write(self.config_dir.join("mcp.ron"), encoded.as_bytes())
            .map_err(|error| error.to_string())
    }
}
