#[cfg(feature = "host")]
use std::fs::{Metadata, OpenOptions};
#[cfg(feature = "host")]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
#[cfg(feature = "service")]
use std::os::unix::process::CommandExt;
#[cfg(feature = "host")]
use std::path::Path;
#[cfg(feature = "service")]
use std::process::Command;
#[cfg(feature = "host")]
use std::time::UNIX_EPOCH;

use super::PathSeparator;
#[cfg(all(feature = "service", not(target_os = "macos")))]
use super::TerminalSandboxSpec;
#[cfg(feature = "service")]
use super::{AgentCommand, AgentProcessGroup};
#[cfg(all(feature = "host", not(target_os = "macos")))]
use super::{CredentialPresence, CredentialRead, CredentialStorageSupport, CredentialWrite};
#[cfg(feature = "host")]
use super::{FileIdentity, RegularReadonlyFlags};
#[cfg(all(feature = "service", not(target_os = "macos")))]
use crate::acp::transport::sandbox::{SandboxFailure, SandboxWrapped};

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(':')
    }
}

#[cfg(feature = "service")]
impl From<&mut Command> for AgentProcessGroup {
    fn from(command: &mut Command) -> Self {
        command.process_group(0);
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

#[cfg(all(feature = "service", not(target_os = "macos")))]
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
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "host")]
impl TryFrom<(&Path, &Metadata)> for FileIdentity {
    type Error = String;

    fn try_from((path, metadata): (&Path, &Metadata)) -> Result<Self, String> {
        let _ = path;
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos());
        Ok(Self(format!(
            "unix:{}:{}:{created:?}",
            metadata.dev(),
            metadata.ino()
        )))
    }
}

#[cfg(all(feature = "host", not(target_os = "macos")))]
impl From<()> for CredentialStorageSupport {
    fn from((): ()) -> Self {
        Self(false)
    }
}

#[cfg(all(feature = "host", not(target_os = "macos")))]
impl From<&str> for CredentialPresence {
    fn from(_variable: &str) -> Self {
        Self(false)
    }
}

#[cfg(all(feature = "host", not(target_os = "macos")))]
impl TryFrom<(&Path, &str)> for CredentialRead {
    type Error = String;

    fn try_from((_application_data, _variable): (&Path, &str)) -> Result<Self, String> {
        Ok(Self(None))
    }
}

#[cfg(all(feature = "host", not(target_os = "macos")))]
impl TryFrom<(&str, &[u8])> for CredentialWrite {
    type Error = String;

    fn try_from((_variable, _value): (&str, &[u8])) -> Result<Self, String> {
        Err("credential storage is not supported on this platform".into())
    }
}
