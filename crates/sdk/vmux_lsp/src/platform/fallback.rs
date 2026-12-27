use std::process::{Command, Stdio};

use super::{LinterOutput, LinterRunSpec, LspServerCommand, LspServerCommandSpec};

impl From<LspServerCommandSpec<'_>> for LspServerCommand {
    fn from(spec: LspServerCommandSpec<'_>) -> Self {
        let _ = (spec.path_env, spec.env);
        let mut command = Command::new(spec.program);
        command.args(spec.args);
        Self(command)
    }
}

impl From<LinterRunSpec> for LinterOutput {
    fn from(mut spec: LinterRunSpec) -> Self {
        Self(spec.command.stdin(Stdio::null()).output().ok())
    }
}
