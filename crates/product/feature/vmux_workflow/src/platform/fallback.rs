use std::process::Command;

use super::WorkflowProcessGroup;

impl From<&mut Command> for WorkflowProcessGroup {
    fn from(_cmd: &mut Command) -> Self {
        Self(())
    }
}
