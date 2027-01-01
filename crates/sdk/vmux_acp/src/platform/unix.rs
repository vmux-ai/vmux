use std::os::unix::process::CommandExt;
use std::process::Command;

#[cfg(not(target_os = "macos"))]
use super::TerminalSandboxSpec;
use super::{AgentCommand, AgentProcessGroup, PathSeparator};
#[cfg(not(target_os = "macos"))]
use crate::transport::sandbox::{SandboxFailure, SandboxWrapped};

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(':')
    }
}

impl From<&mut Command> for AgentProcessGroup {
    fn from(command: &mut Command) -> Self {
        command.process_group(0);
        Self(())
    }
}

impl From<(&str, &[String], &[(String, String)])> for AgentCommand {
    fn from((program, args, env): (&str, &[String], &[(String, String)])) -> Self {
        let _ = env;
        let mut command = Command::new(program);
        command.args(args);
        Self(command)
    }
}

#[cfg(not(target_os = "macos"))]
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
