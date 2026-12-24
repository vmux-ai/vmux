#[cfg(feature = "app")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "app")]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
#[cfg(feature = "service")]
use std::os::unix::process::CommandExt;
#[cfg(feature = "app")]
use std::path::Path;
#[cfg(all(feature = "service", not(target_os = "macos")))]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;
#[cfg(feature = "app")]
use std::time::UNIX_EPOCH;

#[cfg(not(target_os = "macos"))]
use super::AcpPlatform;
#[cfg(all(feature = "service", not(target_os = "macos")))]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

pub(super) struct UnixHost;

impl UnixHost {
    #[cfg(feature = "service")]
    pub(super) fn configure_agent_process_group(command: &mut Command) {
        command.process_group(0);
    }

    #[cfg(feature = "app")]
    pub(super) fn apply_regular_readonly_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "app")]
    pub(super) fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String> {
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
}

#[cfg(not(target_os = "macos"))]
pub(crate) struct Host;

#[cfg(not(target_os = "macos"))]
impl AcpPlatform for Host {
    fn path_separator() -> char {
        ':'
    }

    #[cfg(feature = "service")]
    fn configure_agent_process_group(command: &mut Command) {
        UnixHost::configure_agent_process_group(command);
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
        UnixHost::apply_regular_readonly_flags(options);
    }

    #[cfg(feature = "app")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String> {
        UnixHost::file_identity(path, metadata)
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
