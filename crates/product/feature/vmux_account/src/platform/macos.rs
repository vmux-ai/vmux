#[cfg(feature = "local")]
use std::fs::OpenOptions;
#[cfg(feature = "local")]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(feature = "cloud")]
use std::path::PathBuf;

#[cfg(feature = "cloud")]
use zeroize::Zeroizing;

use super::AccountPlatform;

pub(crate) struct Platform;

impl AccountPlatform for Platform {
    #[cfg(feature = "local")]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }

    #[cfg(feature = "cloud")]
    fn supports_secure_credentials() -> bool {
        true
    }

    #[cfg(feature = "cloud")]
    fn load_existing_account_credential(
        data: PathBuf,
        scope: String,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        vmux_profile::account_credentials::AccountCredentials::at(data, scope).load_existing()
    }

    #[cfg(feature = "cloud")]
    fn load_or_create_account_credential(
        data: PathBuf,
        scope: String,
        proposed: &[u8],
    ) -> Result<(Zeroizing<Vec<u8>>, bool), String> {
        vmux_profile::account_credentials::AccountCredentials::at(data, scope)
            .load_or_create(proposed)
    }

    #[cfg(feature = "feature-flags")]
    fn supports_feature_flag_admin() -> bool {
        true
    }
}
