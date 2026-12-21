use std::fs::OpenOptions;
use std::process::{Child, Command};

use crate::platform::WorkflowPlatform;

pub(crate) struct Host;

impl WorkflowPlatform for Host {
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn configure_process_group(_cmd: &mut Command) {}

    fn kill_process_tree(child: &mut Child) {
        let _ = child.kill();
    }
}
