use std::borrow::Cow;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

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

    fn ensure_webview_runtime() -> Result<(), wry::Error> {
        Ok(())
    }

    fn pump_webview_events() {}

    fn configure_webview_builder(
        builder: wry::WebViewBuilder<'static>,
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
