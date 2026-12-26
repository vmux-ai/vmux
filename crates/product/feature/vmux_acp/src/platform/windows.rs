#[cfg(feature = "host")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "service")]
use std::os::windows::process::CommandExt;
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
#[cfg(feature = "service")]
use crate::executable::{
    PathExtList, WindowsCommandSpec, WindowsExecutableLookup, WindowsInvocation,
};

#[cfg(feature = "service")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) struct Host;

impl AcpPlatform for Host {
    fn path_separator() -> char {
        ';'
    }

    #[cfg(feature = "service")]
    fn configure_agent_process_group(command: &mut Command) {
        command.creation_flags(CREATE_NO_WINDOW);
    }

    #[cfg(feature = "service")]
    fn prepare_agent_command(program: &str, args: &[String], env: &[(String, String)]) -> Command {
        let path_env = env
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATH"))
            .map(|(_, value)| value.clone())
            .or_else(|| {
                vmux_path::Executable::system_path_env()
                    .map(|value| value.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        let pathext = env
            .iter()
            .rev()
            .find(|(key, _)| key.eq_ignore_ascii_case("PATHEXT"))
            .map(|(_, value)| PathExtList::from(value.as_str()))
            .unwrap_or_else(|| {
                PathExtList::from_env_value(std::env::var("PATHEXT").ok().as_deref())
            });
        let resolved = WindowsExecutableLookup::new(program, path_env, pathext)
            .resolve()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| program.to_string());
        let invocation = WindowsInvocation::try_from(WindowsCommandSpec {
            program: resolved.clone(),
            args: args.to_vec(),
        });
        let mut command = match invocation {
            Ok(plan) if plan.uses_cmd_wrapper => {
                let mut cmd = Command::new(&plan.program);
                cmd.args(["/d", "/s", "/c"]);
                if let Some(raw_line) = &plan.raw_cmd_line {
                    cmd.raw_arg(raw_line);
                }
                cmd
            }
            Ok(plan) => {
                let mut cmd = Command::new(&plan.program);
                cmd.args(&plan.args);
                cmd
            }
            Err(_) => {
                let mut cmd = Command::new(&resolved);
                cmd.args(args);
                cmd
            }
        };
        command.creation_flags(CREATE_NO_WINDOW);
        command
    }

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
