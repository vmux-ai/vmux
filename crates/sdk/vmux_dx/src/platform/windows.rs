#[cfg(feature = "development")]
use std::path::{Path, PathBuf};

use super::Host;
#[cfg(feature = "development")]
use super::{BinaryenHomeDir, CefHelperCacheDir, CefSdkCacheDir, QuarantineCleared, ToolCacheDir};
#[cfg(feature = "development")]
use crate::doctor::{BrowserRuntimeProbe, BrowserRuntimeState};
#[cfg(feature = "development")]
use crate::environment::{EnvVar, Environment};

impl Host {
    pub const IS_MACOS: bool = false;

    #[cfg(feature = "development")]
    pub const IS_MACOS_ARM64: bool = false;

    #[cfg(feature = "development")]
    pub const BUNDLE_DEFAULT_LABEL: &'static str = "windows";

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
    fn from((_, env): (&Path, &Environment)) -> Self {
        let webview2 = EnvVar::from((env, "ProgramFiles(x86)"))
            .0
            .or_else(|| EnvVar::from((env, "ProgramFiles")).0)
            .map(|base| PathBuf::from(base).join("Microsoft/EdgeWebView/Application"))
            .filter(|path| path.is_dir());
        match webview2 {
            Some(path) => Self {
                platform: "windows".to_owned(),
                kind: "webview2".to_owned(),
                state: BrowserRuntimeState::Ready,
                detail: format!("WebView2 runtime found at {}", path.display()),
                remediation: None,
            },
            None => Self {
                platform: "windows".to_owned(),
                kind: "webview2".to_owned(),
                state: BrowserRuntimeState::Unavailable,
                detail: "Neither CEF SDK cache nor WebView2 runtime found".to_owned(),
                remediation: Some("Install Edge WebView2 Runtime or run `vmux setup`".into()),
            },
        }
    }
}
