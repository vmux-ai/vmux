#[cfg(feature = "development")]
use std::path::Path;

use super::Host;
#[cfg(feature = "development")]
use super::{BinaryenHomeDir, CefHelperCacheDir, CefSdkCacheDir, QuarantineCleared, ToolCacheDir};
use crate::doctor::{BrowserRuntimeProbe, BrowserRuntimeState};
#[cfg(feature = "development")]
use crate::environment::{CommandSpec, Environment};
#[cfg(feature = "development")]
use std::process::Command;

impl Host {
    pub const IS_MACOS: bool = true;

    #[cfg(feature = "development")]
    pub const IS_MACOS_ARM64: bool = cfg!(target_arch = "aarch64");

    #[cfg(feature = "development")]
    pub const BUNDLE_DEFAULT_LABEL: &'static str = "macos";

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
        let _ = Command::from(CommandSpec(&environment, "xattr", cwd))
            .args(["-d", "com.apple.quarantine"])
            .arg(path)
            .status();
        Self(())
    }
}

#[cfg(feature = "development")]
impl From<(&Path, &Environment)> for BrowserRuntimeProbe {
    fn from(_: (&Path, &Environment)) -> Self {
        let has_webkit = Path::new("/System/Library/Frameworks/WebKit.framework").exists();
        Self {
            platform: "macos".to_owned(),
            kind: if has_webkit { "webkit" } else { "cef" }.to_owned(),
            state: if has_webkit {
                BrowserRuntimeState::FallbackOnly
            } else {
                BrowserRuntimeState::Unavailable
            },
            detail: if has_webkit {
                "CEF SDK cache not populated; macOS WebKit framework available"
            } else {
                "Neither CEF SDK cache nor macOS WebKit framework found"
            }
            .to_owned(),
            remediation: Some("Run `vmux setup` to cache the CEF desktop runtime".to_owned()),
        }
    }
}
