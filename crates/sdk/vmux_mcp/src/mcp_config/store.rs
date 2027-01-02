use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;
use vmux_path::BoundedRegular;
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
        match String::try_from(BoundedRegular(path.as_ref(), MAX_CONFIG_READ_BYTES)) {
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
        let lock = vmux_path::FileLock::try_from((store.config_dir.join(".mcp.ron.lock")).as_ref())
            .map(|lock| lock.0)
            .map_err(|error| error.to_string())?;
        vmux_path::BlockingExclusiveFileLock::try_from(&lock)
            .map(|_| ())
            .map_err(|error| error.to_string())?;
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
        vmux_path::AtomicPublication::from((
            (store.config_dir.join("mcp.ron")).as_ref(),
            encoded.as_bytes(),
        ))
        .result
        .map_err(|error| error.to_string())?;
        Ok(Self)
    }
}

#[cfg(test)]
impl McpConfigStore {
    pub(crate) fn write(&self, config: &ConfigFile) -> Result<(), String> {
        let lock = vmux_path::FileLock::try_from((self.config_dir.join(".mcp.ron.lock")).as_ref())
            .map(|lock| lock.0)
            .map_err(|error| error.to_string())?;
        vmux_path::BlockingExclusiveFileLock::try_from(&lock)
            .map(|_| ())
            .map_err(|error| error.to_string())?;
        let encoded = String::try_from(config)?;
        vmux_path::AtomicPublication::from((
            (self.config_dir.join("mcp.ron")).as_ref(),
            encoded.as_bytes(),
        ))
        .result
        .map_err(|error| error.to_string())
    }
}
