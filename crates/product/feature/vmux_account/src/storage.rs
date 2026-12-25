#[cfg(feature = "release-flags")]
pub(crate) use identity::InstallationIdentityFile;
#[cfg(feature = "local")]
pub(crate) use local::{LocalAccountStorage, PreparedProfileDirectory, ProfileDirectoryCreator};

#[cfg(feature = "release-flags")]
mod identity;
#[cfg(feature = "local")]
mod local;
