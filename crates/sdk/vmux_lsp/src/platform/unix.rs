use std::process::Command;

use vmux_job::process::{BoundedOutput, BoundedProcess};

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
            BoundedProcess::run_output(spec.command, spec.timeout, spec.max_output_bytes)
                .ok()
                .map(BoundedOutput::into_std_output),
        )
    }
}
