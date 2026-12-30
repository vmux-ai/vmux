use std::process::{Command, Output};

use vmux_job::process::BoundedProcess;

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
    fn from(spec: LinterRunSpec) -> Self {
        Self(
            BoundedProcess::try_from((spec.command, spec.timeout, spec.max_output_bytes))
                .ok()
                .map(|process| Output::from(process.0)),
        )
    }
}
