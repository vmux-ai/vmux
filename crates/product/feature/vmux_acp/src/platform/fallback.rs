#[cfg(feature = "host")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;
#[cfg(feature = "host")]
use std::time::UNIX_EPOCH;

use super::AcpPlatform;
#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

pub(crate) struct Host;

impl AcpPlatform for Host {
    fn path_separator() -> char {
        ':'
    }

    #[cfg(feature = "service")]
    fn configure_agent_process_group(_command: &mut Command) {}

    #[cfg(feature = "service")]
    fn wrap_terminal_sandbox(
        _writable_roots: &[PathBuf],
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        Ok(SandboxWrapped { command, args })
    }

    #[cfg(feature = "host")]
    fn apply_regular_readonly_flags(_options: &mut OpenOptions) {}

    #[cfg(feature = "host")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String> {
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos())
            .ok_or("native file creation identity is unavailable")?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        Ok(format!("file:{}:{created}", path.display()))
    }

    #[cfg(feature = "host")]
    fn supports_credential_storage() -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn has_credential(_variable: &str) -> bool {
        false
    }

    #[cfg(feature = "host")]
    fn read_credential(
        _application_data: &Path,
        _variable: &str,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }

    #[cfg(feature = "host")]
    fn write_credential(_variable: &str, _value: &[u8]) -> Result<(), String> {
        Err("credential storage is not supported on this platform".into())
    }
}
