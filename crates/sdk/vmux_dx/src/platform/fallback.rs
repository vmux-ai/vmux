#[cfg(feature = "development")]
use std::env::consts;
#[cfg(feature = "development")]
use std::path::Path;

use super::Host;
#[cfg(feature = "development")]
use super::{BinaryenHomeDir, CefHelperCacheDir, CefSdkCacheDir, QuarantineCleared, ToolCacheDir};
#[cfg(feature = "development")]
use crate::doctor::{BrowserRuntimeProbe, BrowserRuntimeState};
#[cfg(feature = "development")]
use crate::environment::Environment;

impl Host {
    pub const IS_MACOS: bool = false;

    #[cfg(feature = "development")]
    pub const IS_MACOS_ARM64: bool = false;

    #[cfg(feature = "development")]
    pub const BUNDLE_DEFAULT_LABEL: &'static str = "desktop";

    #[cfg(feature = "development")]
    pub(crate) const DIOXUS_RELEASE_ASSET: &'static str = if cfg!(target_arch = "aarch64") {
        "dx-aarch64-unknown-linux-gnu.tar.gz"
    } else {
        "dx-x86_64-unknown-linux-gnu.tar.gz"
    };

    #[cfg(feature = "development")]
    pub(crate) const BINARYEN_ARCHITECTURE: &'static str = if cfg!(target_arch = "aarch64") {
        "aarch64-linux"
    } else {
        "x86_64-linux"
    };

    #[cfg(feature = "development")]
    pub(crate) const TAILWIND_PLATFORM: &'static str = if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-x64"
    };

    #[cfg(feature = "development")]
    pub(crate) const CLONE_DIR_FLAGS: &'static [&'static str] = &["--reflink=always", "-a"];
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for CefSdkCacheDir {
    fn from((home, xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(
            xdg_cache_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".cache"))
                .join("vmux/cef-sdk"),
        )
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for CefHelperCacheDir {
    fn from((home, xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(
            xdg_cache_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".cache"))
                .join("vmux/cef-debug-render-process"),
        )
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for ToolCacheDir {
    fn from((home, xdg_cache_home): (&Path, Option<&Path>)) -> Self {
        Self(
            xdg_cache_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".cache"))
                .join("vmux/tools"),
        )
    }
}

#[cfg(feature = "development")]
impl From<(&Path, Option<&Path>)> for BinaryenHomeDir {
    fn from((home, xdg_data_home): (&Path, Option<&Path>)) -> Self {
        Self(
            xdg_data_home
                .map(Path::to_path_buf)
                .unwrap_or_else(|| home.join(".local/share"))
                .join(".dx"),
        )
    }
}

#[cfg(feature = "development")]
impl From<(&Environment, &Path, &Path)> for QuarantineCleared {
    fn from(_: (&Environment, &Path, &Path)) -> Self {
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<(&Path, &Environment)> for BrowserRuntimeProbe {
    fn from(_: (&Path, &Environment)) -> Self {
        Self {
            platform: consts::OS.to_owned(),
            kind: "unknown".to_owned(),
            state: BrowserRuntimeState::Unavailable,
            detail: "Unsupported platform browser runtime".to_owned(),
            remediation: Some("Configure a supported CEF or native webview runtime".to_owned()),
        }
    }
}
