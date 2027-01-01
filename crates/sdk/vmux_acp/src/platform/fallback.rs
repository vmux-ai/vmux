use std::process::Command;

use super::{AgentCommand, AgentProcessGroup, PathSeparator, TerminalSandboxSpec};
use crate::transport::sandbox::{SandboxFailure, SandboxWrapped};

impl From<()> for PathSeparator {
    fn from((): ()) -> Self {
        Self(':')
    }
}

impl From<&mut Command> for AgentProcessGroup {
    fn from(_command: &mut Command) -> Self {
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
