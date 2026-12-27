#[cfg(feature = "host")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::path::Path;
#[cfg(feature = "service")]
use std::process::Command;
#[cfg(feature = "host")]
use std::time::UNIX_EPOCH;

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

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(':')
    }
}

#[cfg(feature = "service")]
impl From<&mut Command> for AgentProcessGroup {
    fn from(_command: &mut Command) -> Self {
        Self(())
    }
}

#[cfg(feature = "service")]
impl From<(&str, &[String], &[(String, String)])> for AgentCommand {
    fn from((program, args, env): (&str, &[String], &[(String, String)])) -> Self {
        let _ = env;
        let mut command = Command::new(program);
        command.args(args);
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
