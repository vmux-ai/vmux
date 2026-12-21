#[cfg(feature = "local")]
use std::fs::OpenOptions;
#[cfg(feature = "local")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "cloud")]
use std::path::PathBuf;

#[cfg(feature = "feature-flags")]
use bevy_app::{App, Plugin};
#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

#[cfg(any(feature = "local", feature = "cloud"))]
use super::AccountPlatform;

#[cfg(any(feature = "local", feature = "cloud"))]
pub(crate) struct Platform;

#[cfg(any(feature = "local", feature = "cloud"))]
impl AccountPlatform for Platform {
    #[cfg(feature = "local")]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "cloud")]
    fn supports_secure_credentials() -> bool {
        false
    }

    #[cfg(feature = "cloud")]
    fn load_existing_account_credential(
        _data: PathBuf,
        _scope: String,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        Err("secure account credentials are unavailable on this platform".into())
    }

    #[cfg(feature = "cloud")]
    fn load_or_create_account_credential(
        _data: PathBuf,
        _scope: String,
        _proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), String> {
        Err("secure account credentials are unavailable on this platform".into())
    }
}

#[cfg(feature = "feature-flags")]
pub(crate) struct FeatureFlagsPlatformPlugin;

#[cfg(feature = "feature-flags")]
impl Plugin for FeatureFlagsPlatformPlugin {
    fn build(&self, _app: &mut App) {}
}
