use std::borrow::Cow;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;
#[cfg(native_host)]
use std::io::Read;
#[cfg(native_host)]
use std::path::{Path, PathBuf};

#[cfg(target_os = "ios")]
pub use ios::IosWebView as PlatformWebView;
#[cfg(target_os = "linux")]
pub use linux::LinuxWebView as PlatformWebView;
#[cfg(target_os = "macos")]
pub use macos::MacosWebView as PlatformWebView;
#[cfg(target_os = "windows")]
pub use windows::WindowsWebView as PlatformWebView;

#[cfg(target_os = "ios")]
pub(crate) use ios::Host;
#[cfg(target_os = "linux")]
pub(crate) use linux::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(target_os = "windows")]
pub(crate) use windows::Host;

#[cfg(target_os = "macos")]
pub(crate) use macos::PlatformContext;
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

pub(crate) trait PagePlatform {
    const CROSS_HOST_CSP: &'static str = "";

    #[cfg(any(feature = "hot-reload", native_host))]
    fn apply_regular_read_flags(options: &mut OpenOptions);

    #[cfg(native_host)]
    fn read_directory_file(
        root: &Path,
        relative: &str,
        max_bytes: u64,
    ) -> Option<(PathBuf, Vec<u8>)> {
        let canonical_root = std::fs::canonicalize(root).ok()?;
        let canonical_full = std::fs::canonicalize(canonical_root.join(relative)).ok()?;
        if !canonical_full.starts_with(&canonical_root) {
            return None;
        }
        let pre_meta = std::fs::symlink_metadata(&canonical_full).ok()?;
        if pre_meta.file_type().is_symlink()
            || !pre_meta.file_type().is_file()
            || pre_meta.len() > max_bytes
        {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        Self::apply_regular_read_flags(&mut options);
        let file = options.open(&canonical_full).ok()?;
        let meta = file.metadata().ok()?;
        if !meta.file_type().is_file() || meta.len() > max_bytes {
            return None;
        }
        let mut bytes = Vec::with_capacity(meta.len().min(max_bytes) as usize);
        file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= max_bytes).then_some((canonical_full, bytes))
    }

    fn ensure_webview_runtime() -> Result<(), wry::Error> {
        Ok(())
    }

    fn pump_webview_events() {}

    fn configure_webview_builder(
        builder: wry::WebViewBuilder<'static>,
        _context: &PlatformContext,
    ) -> wry::WebViewBuilder<'static> {
        builder
    }

    fn finalize_webview(_raw: &wry::WebView) {}

    fn platform_document_url(document_url: &str) -> String {
        document_url.to_string()
    }

    fn normalize_webview_url<'a>(url: &'a str, _document_url: &str) -> Cow<'a, str> {
        Cow::Borrowed(url)
    }

    #[cfg(any(target_os = "windows", test))]
    fn normalize_webview2_url<'a>(url: &'a str, document_url: &str) -> Cow<'a, str> {
        let Some((doc_scheme, _)) = document_url.split_once("://") else {
            return Cow::Borrowed(url);
        };
        if doc_scheme.eq_ignore_ascii_case("http") || doc_scheme.eq_ignore_ascii_case("https") {
            return Cow::Borrowed(url);
        }
        let rest = url
            .strip_prefix("http://")
            .or_else(|| url.strip_prefix("https://"));
        let Some(rest) = rest else {
            return Cow::Borrowed(url);
        };
        let Some(prefix) = rest.get(..doc_scheme.len()) else {
            return Cow::Borrowed(url);
        };
        if !prefix.eq_ignore_ascii_case(doc_scheme) {
            return Cow::Borrowed(url);
        }
        let Some(after_dot) = rest
            .get(doc_scheme.len()..)
            .and_then(|s| s.strip_prefix('.'))
        else {
            return Cow::Borrowed(url);
        };
        Cow::Owned(format!("{doc_scheme}://{after_dot}"))
    }
}
