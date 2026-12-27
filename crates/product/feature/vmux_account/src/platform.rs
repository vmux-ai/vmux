#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

#[cfg(all(not(unix), feature = "feature-flags"))]
pub(crate) use fallback::FeatureFlagsPlatformPlugin;
#[cfg(all(not(unix), feature = "cloud"))]
pub(crate) use fallback::SUPPORTS_SECURE_CREDENTIALS;
#[cfg(all(target_os = "macos", feature = "feature-flags"))]
pub(crate) use macos::FeatureFlagsPlatformPlugin;
#[cfg(all(target_os = "macos", feature = "cloud"))]
pub(crate) use macos::SUPPORTS_SECURE_CREDENTIALS;
#[cfg(all(unix, not(target_os = "macos"), feature = "feature-flags"))]
pub(crate) use unix::FeatureFlagsPlatformPlugin;
#[cfg(all(unix, not(target_os = "macos"), feature = "cloud"))]
pub(crate) use unix::SUPPORTS_SECURE_CREDENTIALS;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, not(target_os = "macos")))]
mod unix;

#[cfg(feature = "local")]
pub(crate) struct RegularReadFlags(pub(crate) ());

#[cfg(feature = "cloud")]
pub(crate) struct ExistingAccountCredential(pub(crate) Option<Zeroizing<Vec<u8>>>);

#[cfg(feature = "cloud")]
pub(crate) struct AccountCredentialMaterial(pub(crate) (Zeroizing<Vec<u8>>, bool));
