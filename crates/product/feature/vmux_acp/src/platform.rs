#[cfg(feature = "host")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::path::Path;
#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;

#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(feature = "service", any(target_os = "macos", test)))]
pub(crate) mod seatbelt;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

pub(crate) trait AcpPlatform {
    fn path_separator() -> char;

    #[cfg(feature = "service")]
    fn configure_agent_process_group(command: &mut Command);

    #[cfg(feature = "service")]
    fn prepare_agent_command(program: &str, args: &[String], env: &[(String, String)]) -> Command {
        let _ = env;
        let mut command = Command::new(program);
        command.args(args);
        command
    }

    #[cfg(feature = "service")]
    fn wrap_terminal_sandbox(
        writable_roots: &[PathBuf],
        command: String,
        args: Vec<String>,
    ) -> Result<SandboxWrapped, SandboxFailure>;

    #[cfg(feature = "host")]
    fn apply_regular_readonly_flags(options: &mut OpenOptions);

    #[cfg(feature = "host")]
    fn file_identity(path: &Path, metadata: &Metadata) -> Result<String, String>;

    #[cfg(feature = "host")]
    fn supports_credential_storage() -> bool;

    #[cfg(feature = "host")]
    fn has_credential(variable: &str) -> bool;

    #[cfg(feature = "host")]
    fn read_credential(application_data: &Path, variable: &str) -> Result<Option<String>, String>;

    #[cfg(feature = "host")]
    fn write_credential(variable: &str, value: &[u8]) -> Result<(), String>;
}
