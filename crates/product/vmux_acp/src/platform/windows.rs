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

#[cfg(feature = "service")]
use vmux_path::EnvText;

use super::PathSeparator;
#[cfg(feature = "service")]
use super::{AgentCommand, AgentProcessGroup, TerminalSandboxSpec};
#[cfg(feature = "host")]
use super::{
    CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite, FileIdentity,
    RegularReadonlyFlags,
};
#[cfg(feature = "service")]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};
#[cfg(feature = "service")]
use crate::executable::{
    PathExtList, WindowsCommandSpec, WindowsExecutableLookup, WindowsInvocation,
};

#[cfg(feature = "service")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(';')
    }
}

#[cfg(feature = "service")]
impl From<&mut Command> for AgentProcessGroup {
    fn from(command: &mut Command) -> Self {
        command.creation_flags(CREATE_NO_WINDOW);
        Self(())
    }
}

#[cfg(feature = "service")]
impl From<(&str, &[String], &[(String, String)])> for AgentCommand {
    fn from((program, args, env): (&str, &[String], &[(String, String)])) -> Self {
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
            .unwrap_or_else(|| PathExtList::from(EnvText::from("PATHEXT").0.as_deref()));
        let resolved = Option::<PathBuf>::from(&WindowsExecutableLookup {
            command: program.to_string(),
            path_env,
            pathext,
        })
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
        Self(command)
    }
}

#[cfg(feature = "service")]
impl TryFrom<TerminalSandboxSpec<'_>> for SandboxWrapped {
    type Error = SandboxFailure;

    fn try_from(spec: TerminalSandboxSpec<'_>) -> Result<Self, SandboxFailure> {
        let _ = spec.writable_roots;
        Ok(Self {
            command: spec.command,
            args: spec.args,
        })
    }
}

#[cfg(feature = "host")]
impl From<&mut OpenOptions> for RegularReadonlyFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&Path, &Metadata)> for FileIdentity {
    type Error = String;

    fn try_from((path, metadata): (&Path, &Metadata)) -> Result<Self, String> {
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos())
            .ok_or("native file creation identity is unavailable")?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        Ok(Self(format!("file:{}:{created}", path.display())))
    }
}

#[cfg(feature = "host")]
impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(false)
    }
}

#[cfg(feature = "host")]
impl From<&str> for CredentialPresence {
    fn from(_variable: &str) -> Self {
        Self(false)
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((_application_data, _variable): (&Path, &str)) -> Result<Self, String> {
        Ok(Self(None))
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((_variable, _value): (&str, &[u8])) -> Result<Self, String> {
        Err("credential storage is not supported on this platform".into())
    }
}
