use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output};
use std::time::Duration;

use bevy_ecs::prelude::Resource;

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

pub(crate) struct LinterCommand(pub(crate) Command);

impl From<&Path> for LinterCommand {
    fn from(program: &Path) -> Self {
        Self(Command::new(program))
    }
}

pub(crate) struct LspServerCommandSpec<'a> {
    pub(crate) program: &'a str,
    pub(crate) args: &'a [String],
    pub(crate) path_env: &'a OsStr,
    pub(crate) env: &'a LspEnvConfig,
}

pub(crate) struct LspServerCommand(pub(crate) Command);

pub(crate) struct LinterRunSpec {
    pub(crate) command: Command,
    pub(crate) timeout: Duration,
    pub(crate) max_output_bytes: usize,
}

pub(crate) struct LinterOutput(pub(crate) Option<Output>);
