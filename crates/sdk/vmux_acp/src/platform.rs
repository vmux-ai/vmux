use std::path::PathBuf;
use std::process::Command;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
pub(crate) mod seatbelt;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy)]
pub(crate) struct PathSeparator(pub(crate) char);

#[derive(Clone, Copy)]
pub(crate) struct AgentProcessGroup(pub(crate) ());

pub(crate) struct AgentCommand(pub(crate) Command);

pub(crate) struct TerminalSandboxSpec<'a> {
    pub(crate) writable_roots: &'a [PathBuf],
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
}
