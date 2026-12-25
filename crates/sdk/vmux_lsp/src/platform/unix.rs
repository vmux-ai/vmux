use std::process::{Command, Output};
use std::time::Duration;

use vmux_job::process::{BoundedOutput, BoundedProcess};

use super::LspPlatform;

pub(crate) struct Host;

impl LspPlatform for Host {
    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output> {
        BoundedProcess::run_output(command, timeout, max_output_bytes)
            .ok()
            .map(BoundedOutput::into_std_output)
    }
}
