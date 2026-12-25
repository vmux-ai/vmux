use std::process::{Command, Output, Stdio};
use std::time::Duration;

use super::LspPlatform;

pub(crate) struct Host;

impl LspPlatform for Host {
    fn run_linter_command(
        mut command: Command,
        _timeout: Duration,
        _max_output_bytes: usize,
    ) -> Option<Output> {
        command.stdin(Stdio::null()).output().ok()
    }
}
