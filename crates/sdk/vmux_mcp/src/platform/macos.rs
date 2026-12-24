use std::path::Path;
use std::process::Command;

use super::McpPlatform;

pub(crate) struct Platform;

impl McpPlatform for Platform {
    fn open_external_url(url: &str) -> Result<(), String> {
        let status = Command::new("open")
            .arg(url)
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("System browser failed ({status})"));
        }
        Ok(())
    }

    fn clear_fallback_oauth_credentials(path: &Path) {
        let _ = vmux_tool::io::LocalFs(path).remove_file();
    }
}
