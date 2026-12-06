use std::fs;
use std::path::Path;

use crate::Result;

#[cfg(target_os = "macos")]
pub(crate) use macos::MacosCapture;
#[cfg(target_os = "macos")]
pub(crate) use mcp::{McpClient, available_acp_agents, call_tool, default_seed};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod mcp;

pub(crate) struct PresetCatalogIo;

impl PresetCatalogIo {
    pub(crate) fn read(path: &Path) -> Result<String> {
        fs::read_to_string(path).map_err(|error| {
            format!(
                "Failed to read screenshot preset catalog {}: {error}",
                path.display()
            )
            .into()
        })
    }
}
