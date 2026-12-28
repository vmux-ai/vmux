use std::path::Path;
use std::process::Command;

use vmux_tool::io::LocalFs;

use super::{ClearedFallbackOauthCredentials, OpenedExternalUrl};

impl TryFrom<&str> for OpenedExternalUrl {
    type Error = String;

    fn try_from(url: &str) -> Result<Self, Self::Error> {
        let status = Command::new("open")
            .arg(url)
            .status()
            .map_err(|error| error.to_string())?;
        if !status.success() {
            return Err(format!("System browser failed ({status})"));
        }
        Ok(Self(()))
    }
}

impl From<&Path> for ClearedFallbackOauthCredentials {
    fn from(path: &Path) -> Self {
        let _ = LocalFs(path).remove_file();
        Self(())
    }
}
