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
        true
    }

    #[cfg(feature = "development")]
    fn is_macos_arm64() -> bool {
        cfg!(target_arch = "aarch64")
    }

    #[cfg(feature = "development")]
    fn bundle_default() -> BundlePlatform {
        BundlePlatform::Macos
    }

    #[cfg(feature = "development")]
    fn cef_sdk_cache_dir(home: &Path, _xdg_cache_home: Option<&Path>) -> PathBuf {
        home.join("Library/Caches/Vmux/cef-sdk")
    }

    #[cfg(feature = "development")]
    fn cef_helper_cache_dir(home: &Path, _xdg_cache_home: Option<&Path>) -> PathBuf {
        home.join("Library/Caches/Vmux/cef-debug-render-process")
    }

    #[cfg(feature = "development")]
    fn tool_cache_dir(home: &Path, _xdg_cache_home: Option<&Path>) -> PathBuf {
        home.join("Library/Caches/Vmux/tools")
    }

    #[cfg(feature = "development")]
    fn binaryen_home_dir(home: &Path, _xdg_data_home: Option<&Path>) -> PathBuf {
        home.join(".dx")
    }

    #[cfg(feature = "development")]
    fn reset_data_base(environment: &Environment) -> Result<PathBuf> {
        Ok(PathBuf::from(environment.required("HOME")?).join("Library/Application Support/Vmux"))
    }

    #[cfg(feature = "development")]
    fn dioxus_release_asset() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "dx-aarch64-apple-darwin.tar.gz"
        } else {
            "dx-x86_64-apple-darwin.tar.gz"
        }
    }

    #[cfg(feature = "development")]
    fn binaryen_architecture() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "arm64-macos"
        } else {
            "x86_64-macos"
        }
    }

    #[cfg(feature = "development")]
    fn tailwind_platform() -> &'static str {
        if cfg!(target_arch = "aarch64") {
            "macos-arm64"
        } else {
            "macos-x64"
        }
    }

    #[cfg(feature = "development")]
    fn clone_dir_flags() -> &'static [&'static str] {
        &["-cR"]
    }

    #[cfg(feature = "development")]
    fn clear_quarantine(environment: &Environment, cwd: &Path, path: &Path) {
        let _ = environment
            .command("xattr", cwd)
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .status();
    }
}
