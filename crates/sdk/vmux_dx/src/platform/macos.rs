#[cfg(feature = "development")]
use std::path::Path;

use super::Host;
#[cfg(feature = "development")]
use super::{BinaryenHomeDir, CefHelperCacheDir, CefSdkCacheDir, QuarantineCleared, ToolCacheDir};
#[cfg(feature = "development")]
use crate::bundle::BundlePlatform;
#[cfg(feature = "development")]
use crate::environment::Environment;

impl Host {
    pub(crate) const IS_MACOS: bool = true;

    #[cfg(feature = "development")]
    pub(crate) const IS_MACOS_ARM64: bool = cfg!(target_arch = "aarch64");

    #[cfg(feature = "development")]
    pub(crate) const BUNDLE_DEFAULT: BundlePlatform = BundlePlatform::Macos;

    #[cfg(feature = "development")]
    pub(crate) const DIOXUS_RELEASE_ASSET: &'static str = if cfg!(target_arch = "aarch64") {
        "dx-aarch64-apple-darwin.tar.gz"
    } else {
        "dx-x86_64-apple-darwin.tar.gz"
    };

    #[cfg(feature = "development")]
    pub(crate) const BINARYEN_ARCHITECTURE: &'static str = if cfg!(target_arch = "aarch64") {
        "arm64-macos"
    } else {
        "x86_64-macos"
    };

    #[cfg(feature = "development")]
    pub(crate) const TAILWIND_PLATFORM: &'static str = if cfg!(target_arch = "aarch64") {
        "macos-arm64"
    } else {
        "macos-x64"
    };

    #[cfg(feature = "development")]
    pub(crate) const CLONE_DIR_FLAGS: &'static [&'static str] = &["-cR"];
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for CefSdkCacheDir {
    fn from((home, _xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(home.join("Library/Caches/Vmux/cef-sdk"))
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for CefHelperCacheDir {
    fn from((home, _xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(home.join("Library/Caches/Vmux/cef-debug-render-process"))
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for ToolCacheDir {
    fn from((home, _xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(home.join("Library/Caches/Vmux/tools"))
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for BinaryenHomeDir {
    fn from((home, _xdg_data_home): (&Path, Option<&Path>)) -> Self {
        Self(home.join(".dx"))
    }
}

#[cfg(feature = "development")]
impl From<(&Environment, &Path, &Path)> for QuarantineCleared {
    fn from((environment, cwd, path): (&Environment, &Path, &Path)) -> Self {
        let _ = environment
            .command("xattr", cwd)
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .status();
        Self(())
    }
}
