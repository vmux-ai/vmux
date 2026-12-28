use std::path::Path;
use std::process::Command;

use super::{ClearedFallbackOauthCredentials, OpenedExternalUrl};

impl TryFrom<&str> for OpenedExternalUrl {
    type Error = String;

    fn try_from(url: &str) -> Result<Self, Self::Error> {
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
        Ok(Self(()))
    }
}

impl From<&Path> for ClearedFallbackOauthCredentials {
    fn from(_path: &Path) -> Self {
        Self(())
    }
}
