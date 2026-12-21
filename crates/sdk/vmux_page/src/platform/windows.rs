use std::borrow::Cow;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

use tracing::error;
use wry::{Theme, WebViewExtWindows};

use super::PagePlatform;
use crate::webview::Appearance;

pub(crate) struct Host;

impl PagePlatform for Host {
    const CROSS_HOST_CSP: &'static str = " http://vmux.favicon http://vmux.map";

    #[cfg(any(feature = "hot-reload", native_host))]
    fn apply_regular_read_flags(_options: &mut OpenOptions) {}

    fn platform_document_url(document_url: &str) -> String {
        if let Some((scheme, rest)) = document_url.split_once("://")
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
        {
            return format!("http://{scheme}.{rest}");
        }
        document_url.to_string()
    }

    fn normalize_webview_url<'a>(url: &'a str, document_url: &str) -> Cow<'a, str> {
        Self::normalize_webview2_url(url, document_url)
    }
}

pub struct WindowsWebView<'a>(pub &'a wry::WebView);

impl WindowsWebView<'_> {
    pub fn reload_ignore_cache(&self) -> bool {
        self.0
            .reload()
            .inspect_err(|e| error!("vmux_page: reload failed on Windows: {e}"))
            .is_ok()
    }

    pub fn bounds(&self) -> Option<wry::Rect> {
        self.0.bounds().ok()
    }

    pub fn set_appearance(&self, appearance: Appearance, transparent: bool) {
        let theme = match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
            Appearance::System => Theme::Auto,
        };
        if let Err(error) = self.0.set_theme(theme) {
            error!("vmux_page: set_theme failed on Windows: {error}");
        }
        let rgba = appearance.surface_rgba(transparent);
        if let Err(error) = self.0.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Windows: {error}");
        }
    }
}
