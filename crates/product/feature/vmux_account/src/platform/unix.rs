#[cfg(feature = "local")]
use std::fs::OpenOptions;
#[cfg(feature = "local")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "cloud")]
use std::path::PathBuf;

#[cfg(feature = "feature-flags")]
use bevy_app::{App, Plugin};

#[cfg(feature = "local")]
use super::RegularReadFlags;
#[cfg(feature = "cloud")]
use super::{AccountCredentialMaterial, ExistingAccountCredential};

#[cfg(feature = "cloud")]
pub(crate) const SUPPORTS_SECURE_CREDENTIALS: bool = false;

#[cfg(feature = "local")]
impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

#[cfg(feature = "cloud")]
impl TryFrom<(PathBuf, String)> for ExistingAccountCredential {
    type Error = String;

    fn try_from((_data, _scope): (PathBuf, String)) -> Result<Self, String> {
        Err("secure account credentials are unavailable on this platform".into())
    }
}

#[cfg(feature = "cloud")]
impl TryFrom<(PathBuf, String, &[u8])> for AccountCredentialMaterial {
    type Error = String;

    fn try_from((_data, _scope, _proposed): (PathBuf, String, &[u8])) -> Result<Self, String> {
        Err("secure account credentials are unavailable on this platform".into())
    }
}

#[cfg(feature = "feature-flags")]
pub(crate) struct FeatureFlagsPlatformPlugin;

#[cfg(feature = "feature-flags")]
impl Plugin for FeatureFlagsPlatformPlugin {
    fn build(&self, _app: &mut App) {}
}
