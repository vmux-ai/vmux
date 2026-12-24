#[cfg(feature = "app")]
use std::fs::{Metadata, OpenOptions};
#[cfg(any(feature = "app", feature = "service"))]
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;

use super::AcpPlatform;
#[cfg(feature = "service")]
use super::seatbelt::SeatbeltProfile;
use super::unix::Host as UnixHost;
#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

pub(crate) struct Host;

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
        writable_roots: &[PathBuf],
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure> {
        if !Path::new(SeatbeltProfile::BINARY).is_file() {
            return Err(SandboxFailure::ApplyFailed(format!(
                "{} not found",
                SeatbeltProfile::BINARY
            )));
        }
        Ok(SandboxWrapped {
            command: SeatbeltProfile::BINARY.to_string(),
            args: SeatbeltProfile(writable_roots).args(command, args),
        })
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
        true
    }

    #[cfg(feature = "app")]
    fn has_credential(variable: &str) -> bool {
        let store = vmux_ecs::profile::CredentialStore::current("acp");
        matches!(store.read(variable), Ok(Some(key)) if !key.is_empty())
    }

    #[cfg(feature = "app")]
    fn read_credential(application_data: &Path, variable: &str) -> Result<Option<String>, String> {
        let store = vmux_ecs::profile::CredentialStore::at(
            vmux_ecs::profile::Profile::current(),
            application_data.to_path_buf(),
            "acp",
        );
        match store.read(variable).map_err(|error| error.to_string())? {
            Some(value) => Ok(std::str::from_utf8(&value).ok().map(str::to_owned)),
            None => Ok(None),
        }
    }

    #[cfg(feature = "app")]
    fn write_credential(variable: &str, value: &[u8]) -> Result<(), String> {
        vmux_ecs::profile::CredentialStore::current("acp")
            .write(variable, value)
            .map_err(|error| error.to_string())
    }
}
