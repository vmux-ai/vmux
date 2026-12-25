use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use bevy_ecs::prelude::Resource;

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::Host;
#[cfg(unix)]
pub(crate) use unix::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct LspEnvConfig {
    pub pathext: Option<String>,
}

pub(crate) trait LspPlatform {
    fn command(program: &Path) -> Command {
        Command::new(program)
    }

    fn prepare_lsp_command(
        program: &str,
        args: &[String],
        path_env: &OsStr,
        env: &LspEnvConfig,
    ) -> Command {
        let _ = (path_env, env);
        let mut command = Command::new(program);
        command.args(args);
        command
    }

    fn run_linter_command(
        command: Command,
        timeout: Duration,
        max_output_bytes: usize,
    ) -> Option<Output>;
}
