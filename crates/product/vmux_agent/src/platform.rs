#[cfg(feature = "service")]
use std::path::PathBuf;
#[cfg(feature = "service")]
use std::process::Command;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(feature = "service", any(target_os = "macos", test)))]
pub(crate) mod seatbelt;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy)]
pub(crate) struct PathSeparator(pub(crate) char);

#[cfg(feature = "service")]
#[derive(Clone, Copy)]
pub(crate) struct AgentProcessGroup(pub(crate) ());

#[cfg(feature = "service")]
pub(crate) struct AgentCommand(pub(crate) Command);

#[cfg(feature = "service")]
pub(crate) struct TerminalSandboxSpec<'a> {
    pub(crate) writable_roots: &'a [PathBuf],
    pub(crate) command: String,
    pub(crate) args: Vec<String>,
}

#[cfg(feature = "host")]
#[derive(Clone, Copy)]
pub(crate) struct RegularReadonlyFlags(pub(crate) ());

#[cfg(feature = "host")]
pub(crate) struct FileIdentity(pub(crate) String);

#[cfg(feature = "host")]
#[derive(Clone, Copy)]
pub(crate) struct CredentialStorageSupport(pub(crate) bool);

#[cfg(feature = "host")]
#[derive(Clone, Copy)]
pub(crate) struct CredentialPresence(pub(crate) bool);

#[cfg(feature = "host")]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct CredentialRead(pub(crate) Option<String>);

#[cfg(feature = "host")]
#[derive(Clone, Copy)]
pub(crate) struct CredentialWrite(pub(crate) ());
