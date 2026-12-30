use std::borrow::Cow;
#[cfg(native_host)]
use std::fs::{self, OpenOptions};
#[cfg(native_host)]
use std::io::Read;
#[cfg(native_host)]
use std::path::{Path, PathBuf};

use wry::WebViewBuilder;

#[cfg(target_os = "ios")]
pub use ios::IosWebView as PlatformWebView;
#[cfg(target_os = "linux")]
pub use linux::LinuxWebView as PlatformWebView;
#[cfg(target_os = "macos")]
pub use macos::MacosWebView as PlatformWebView;
#[cfg(target_os = "windows")]
pub use windows::WindowsWebView as PlatformWebView;

#[cfg(target_os = "ios")]
pub(crate) use ios::{CROSS_HOST_CSP, PlatformWebViewPlugin};
#[cfg(target_os = "linux")]
pub(crate) use linux::{CROSS_HOST_CSP, PlatformWebViewPlugin};
#[cfg(target_os = "macos")]
pub(crate) use macos::{CROSS_HOST_CSP, PlatformContext, PlatformWebViewPlugin};
#[cfg(target_os = "windows")]
pub(crate) use windows::{CROSS_HOST_CSP, PlatformWebViewPlugin};

#[cfg(not(target_os = "macos"))]
pub(crate) type PlatformContext = ();

#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(unix, any(feature = "hot-reload", native_host)))]
mod unix;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(any(feature = "hot-reload", native_host))]
#[derive(Clone, Copy)]
pub(crate) struct RegularReadFlags(pub(crate) ());

#[cfg(native_host)]
pub(crate) struct DirectoryFile(pub(crate) Option<(PathBuf, Vec<u8>)>);

#[cfg(native_host)]
impl From<(&Path, &str, u64)> for DirectoryFile {
    fn from((root, relative, max_bytes): (&Path, &str, u64)) -> Self {
        let Ok(canonical_root) = fs::canonicalize(root) else {
            return Self(None);
        };
        let Ok(canonical_full) = fs::canonicalize(canonical_root.join(relative)) else {
            return Self(None);
        };
        if !canonical_full.starts_with(&canonical_root) {
            return Self(None);
        }
        let Ok(pre_meta) = fs::symlink_metadata(&canonical_full) else {
            return Self(None);
        };
        if pre_meta.file_type().is_symlink()
            || !pre_meta.file_type().is_file()
            || pre_meta.len() > max_bytes
        {
            return Self(None);
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularReadFlags::from(&mut options);
        let Ok(file) = options.open(&canonical_full) else {
            return Self(None);
        };
        let Ok(meta) = file.metadata() else {
            return Self(None);
        };
        if !meta.file_type().is_file() || meta.len() > max_bytes {
            return Self(None);
        }
        let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
        if file.take(max_bytes + 1).read_to_end(&mut bytes).is_err() {
            return Self(None);
        }
        Self((bytes.len() as u64 <= max_bytes).then_some((canonical_full, bytes)))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct WebViewRuntimeReady(pub(crate) ());

pub(crate) struct ConfiguredWebViewBuilder(pub(crate) WebViewBuilder<'static>);

#[derive(Clone, Copy)]
pub(crate) struct FinalizedWebView(pub(crate) ());

pub(crate) struct PlatformDocumentUrl(pub(crate) String);

pub(crate) struct NormalizedWebViewUrl<'a>(pub(crate) Cow<'a, str>);

#[derive(Clone, Copy)]
pub struct WebViewReload(pub bool);

#[derive(Clone, Copy)]
pub struct WebViewAppearance;

#[derive(Clone, Copy)]
pub struct WebViewFocus(pub bool);

#[derive(Clone, Copy)]
pub struct WebViewSiblingOrder;

#[derive(Clone, Copy)]
pub struct WebViewPresentationSettled(pub bool);

#[derive(Clone, Copy)]
pub struct WebViewOpacity;

#[derive(Clone, Copy)]
pub struct WebViewCornerRadius;

#[derive(Clone, Copy)]
pub struct WebViewFocusRing;

#[cfg(any(target_os = "windows", test))]
pub(crate) struct NormalizedWebView2Url<'a>(pub(crate) Cow<'a, str>);

#[cfg(any(target_os = "windows", test))]
impl<'a> From<(&'a str, &str)> for NormalizedWebView2Url<'a> {
    fn from((url, document_url): (&'a str, &str)) -> Self {
        let Some((doc_scheme, _)) = document_url.split_once("://") else {
            return Self(Cow::Borrowed(url));
        };
        if doc_scheme.eq_ignore_ascii_case("http") || doc_scheme.eq_ignore_ascii_case("https") {
            return Self(Cow::Borrowed(url));
        }
        let rest = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"));
        let Some(rest) = rest else {
            return Self(Cow::Borrowed(url));
        };
        let Some(prefix) = rest.get(..doc_scheme.len()) else {
            return Self(Cow::Borrowed(url));
        };
        if !prefix.eq_ignore_ascii_case(doc_scheme) {
            return Self(Cow::Borrowed(url));
        }
        let Some(after_dot) = rest
            .get(doc_scheme.len()..)
            .and_then(|s| s.strip_prefix('.'))
        else {
            return Self(Cow::Borrowed(url));
        };
        Self(Cow::Owned(format!("{doc_scheme}://{after_dot}")))
    }
}
