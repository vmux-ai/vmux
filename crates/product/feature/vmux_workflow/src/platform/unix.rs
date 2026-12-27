use std::os::unix::process::CommandExt;
use std::process::Command;

use super::WorkflowProcessGroup;

impl From<&mut Command> for WorkflowProcessGroup {
    fn from(cmd: &mut Command) -> Self {
        cmd.process_group(0);
        Self(())
    }
}
