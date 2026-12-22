#[cfg(feature = "app")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "app")]
use std::path::Path;
#[cfg(feature = "service")]
use std::process::Command;

#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped, TerminalSandbox};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait AcpPlatform {
    #[cfg(feature = "service")]
    fn configure_agent_process_group(command: &mut Command);

    #[cfg(feature = "service")]
    fn wrap_terminal_sandbox(
        sandbox: &TerminalSandbox,
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure>;

    #[cfg(feature = "app")]
    fn apply_regular_readonly_flags(options: &mut OpenOptions);

    #[cfg(feature = "app")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String>;

    #[cfg(feature = "app")]
    fn supports_credential_storage() -> bool;

    #[cfg(feature = "app")]
    fn has_credential(variable: &str) -> bool;

    #[cfg(feature = "app")]
    fn read_credential(application_data: &Path, variable: &str) -> Result<Option<String>, String>;

    #[cfg(feature = "app")]
    fn write_credential(variable: &str, value: &[u8]) -> Result<(), String>;
}
