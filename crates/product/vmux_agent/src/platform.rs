#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[derive(Clone, Copy)]
pub(crate) struct PathSeparator(pub(crate) char);

#[derive(Clone, Copy)]
pub(crate) struct RegularReadonlyFlags(pub(crate) ());

pub(crate) struct FileIdentity(pub(crate) String);

#[derive(Clone, Copy)]
pub(crate) struct CredentialStorageSupport(pub(crate) bool);

#[derive(Clone, Copy)]
pub(crate) struct CredentialPresence(pub(crate) bool);

#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct CredentialRead(pub(crate) Option<String>);

#[derive(Clone, Copy)]
pub(crate) struct CredentialWrite(pub(crate) ());
