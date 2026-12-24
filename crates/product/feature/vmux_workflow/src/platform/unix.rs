use std::os::unix::process::CommandExt;
use std::process::Command;

use crate::platform::WorkflowPlatform;

pub(crate) struct Host;

impl WorkflowPlatform for Host {
    fn configure_process_group(cmd: &mut Command) {
        cmd.process_group(0);
    }
}
