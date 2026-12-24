use std::process::Command;

use crate::platform::WorkflowPlatform;

pub(crate) struct Host;

impl WorkflowPlatform for Host {
    fn configure_process_group(_cmd: &mut Command) {}
}
