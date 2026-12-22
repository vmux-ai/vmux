#[cfg(feature = "development")]
use std::path::{Path, PathBuf};

use super::DxPlatform;
#[cfg(feature = "development")]
use crate::Result;
#[cfg(feature = "development")]
use crate::bundle::BundlePlatform;
#[cfg(feature = "development")]
use crate::environment::Environment;

pub(crate) struct Platform;

impl DxPlatform for Platform {
    fn is_macos() -> bool {
        false
    }

    #[cfg(feature = "development")]
    fn is_macos_arm64() -> bool {
        false
    }

    #[cfg(feature = "development")]
    fn bundle_default() -> BundlePlatform {
        BundlePlatform::Windows
    }

    #[cfg(feature = "development")]
    fn cef_sdk_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/cef-sdk")
    }

    #[cfg(feature = "development")]
    fn cef_helper_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/cef-debug-render-process")
    }

    #[cfg(feature = "development")]
    fn tool_cache_dir(home: &Path, xdg_cache_home: Option<&Path>) -> PathBuf {
        xdg_cache_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache"))
            .join("vmux/tools")
    }

    #[cfg(feature = "development")]
    fn binaryen_home_dir(home: &Path, xdg_data_home: Option<&Path>) -> PathBuf {
        xdg_data_home
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".local/share"))
            .join(".dx")
    }

    #[cfg(feature = "development")]
    fn reset_data_base(_environment: &Environment) -> Result<PathBuf> {
        Ok(std::env::temp_dir().join("Vmux"))
    }

    #[cfg(feature = "development")]
    fn dioxus_release_asset() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "dx-aarch64-unknown-linux-gnu.tar.gz"
        } else {
            "dx-x86_64-unknown-linux-gnu.tar.gz"
        }
    }

    #[cfg(feature = "development")]
    fn binaryen_architecture() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "aarch64-linux"
        } else {
            "x86_64-linux"
        }
    }

    #[cfg(feature = "development")]
    fn tailwind_platform() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "linux-arm64"
        } else {
            "linux-x64"
        }
    }

    #[cfg(feature = "development")]
    fn clone_dir_flags() -> &'static [&'static str] {
        &["--reflink=always", "-a"]
    }

    #[cfg(feature = "development")]
    fn clear_quarantine(_environment: &Environment, _cwd: &Path, _path: &Path) {}
}
