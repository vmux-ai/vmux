#[cfg(feature = "local")]
use std::fs::OpenOptions;
#[cfg(feature = "cloud")]
use std::path::PathBuf;

#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

#[cfg(all(not(unix), feature = "feature-flags"))]
pub(crate) use fallback::FeatureFlagsPlatformPlugin;
#[cfg(all(target_os = "macos", feature = "feature-flags"))]
pub(crate) use macos::FeatureFlagsPlatformPlugin;
#[cfg(all(unix, not(target_os = "macos"), feature = "feature-flags"))]
pub(crate) use unix::FeatureFlagsPlatformPlugin;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod unix;

#[cfg(all(not(unix), any(feature = "local", feature = "cloud")))]
pub(crate) type Host = fallback::Platform;
#[cfg(all(target_os = "macos", any(feature = "local", feature = "cloud")))]
pub(crate) type Host = macos::Platform;
#[cfg(all(
    unix,
    not(target_os = "macos"),
    any(feature = "local", feature = "cloud")
))]
pub(crate) type Host = unix::Platform;

#[cfg(any(feature = "local", feature = "cloud"))]
pub(crate) trait AccountPlatform {
    #[cfg(feature = "local")]
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(feature = "cloud")]
    fn supports_secure_credentials() -> bool;

    #[cfg(feature = "cloud")]
    fn load_existing_account_credential(
        data: PathBuf,
        scope: String,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String>;

    #[cfg(feature = "cloud")]
    fn load_or_create_account_credential(
        data: PathBuf,
        scope: String,
        proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), String>;
}
