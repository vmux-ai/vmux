use std::path::Path;
use std::process::Command;

use super::McpPlatform;

pub(crate) struct Platform;

impl McpPlatform for Platform {
    fn open_external_url(url: &str) -> Result<(), String> {
        let mut command = if cfg!(target_os = "windows") {
            let mut cmd = Command::new("rundll32.exe");
            cmd.args(["url.dll,FileProtocolHandler", url]);
            cmd
        } else {
            let mut cmd = Command::new("xdg-open");
            cmd.arg(url);
            cmd
        };
        let status = command.status().map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("System browser failed ({status})"));
        }
        Ok(())
    }

    fn clear_fallback_oauth_credentials(_path: &Path) {}
}
