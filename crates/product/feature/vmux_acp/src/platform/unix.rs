#[cfg(feature = "app")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "app")]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
#[cfg(feature = "service")]
use std::os::unix::process::CommandExt;
#[cfg(feature = "app")]
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;
#[cfg(feature = "app")]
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
    fn configure_agent_process_group(command: &mut Command) {
        command.process_group(0);
    }

    #[cfg(feature = "service")]
    fn wrap_terminal_sandbox(
        _writable_roots: &[PathBuf],
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        Ok(SandboxWrapped { command, args })
    }

    #[cfg(feature = "app")]
    fn apply_regular_readonly_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "app")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String> {
        let _ = path;
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos());
        Ok(format!(
            "unix:{}:{}:{created:?}",
            metadata.dev(),
            metadata.ino()
        ))
    }

    #[cfg(feature = "app")]
    fn supports_credential_storage() -> bool {
        false
    }

    #[cfg(feature = "app")]
    fn has_credential(_variable: &str) -> bool {
        false
    }

    #[cfg(feature = "app")]
    fn read_credential(
        _application_data: &Path,
        _variable: &str,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }

    #[cfg(feature = "app")]
    fn write_credential(_variable: &str, _value: &[u8]) -> Result<(), String> {
        Err("credential storage is not supported on this platform".into())
    }
}
