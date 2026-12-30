#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

use bevy_app::{App, Plugin};
use tracing::error;
use wry::{Error as WryError, Theme, WebView, WebViewBuilder, WebViewExtWindows};

#[cfg(any(feature = "hot-reload", native_host))]
use super::RegularReadFlags;
use super::{
    ConfiguredWebViewBuilder, FinalizedWebView, NormalizedWebView2Url, NormalizedWebViewUrl,
    PlatformContext, PlatformDocumentUrl, WebViewAppearance, WebViewReload, WebViewRuntimeReady,
};
use crate::webview::Appearance;

pub(crate) const CROSS_HOST_CSP: &str = " http://vmux.favicon http://vmux.map";

pub(crate) struct PlatformWebViewPlugin;

impl Plugin for PlatformWebViewPlugin {
    fn build(&self, _app: &mut App) {}
}

#[cfg(any(feature = "hot-reload", native_host))]
impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}

impl TryFrom<()> for WebViewRuntimeReady {
    type Error = WryError;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        Ok(Self(()))
    }
}

impl From<(WebViewBuilder<'static>, &PlatformContext)> for ConfiguredWebViewBuilder {
    fn from((builder, _context): (WebViewBuilder<'static>, &PlatformContext)) -> Self {
        Self(builder)
    }
}

impl From<&WebView> for FinalizedWebView {
    fn from(_raw: &WebView) -> Self {
        Self(())
    }
}

impl From<&str> for PlatformDocumentUrl {
    fn from(document_url: &str) -> Self {
        if let Some((scheme, rest)) = document_url.split_once("://")
            && !scheme.eq_ignore_ascii_case("http")
            && !scheme.eq_ignore_ascii_case("https")
        {
            return Self(format!("http://{scheme}.{rest}"));
        }
        Self(document_url.to_string())
    }
}

impl<'a> From<(&'a str, &str)> for NormalizedWebViewUrl<'a> {
    fn from((url, document_url): (&'a str, &str)) -> Self {
        Self(NormalizedWebView2Url::from((url, document_url)).0)
    }
}

#[derive(Clone, Copy)]
pub struct WindowsWebView<'a>(pub &'a WebView);

impl From<WindowsWebView<'_>> for Option<wry::Rect> {
    fn from(view: WindowsWebView<'_>) -> Self {
        view.0.bounds().ok()
    }
}

impl From<WindowsWebView<'_>> for WebViewReload {
    fn from(view: WindowsWebView<'_>) -> Self {
        Self(
            view.0
                .reload()
                .inspect_err(|e| error!("vmux_page: reload failed on Windows: {e}"))
                .is_ok(),
        )
    }
}

impl From<(WindowsWebView<'_>, Appearance, bool)> for WebViewAppearance {
    fn from((view, appearance, transparent): (WindowsWebView<'_>, Appearance, bool)) -> Self {
        let theme = match appearance {
            Appearance::Light => Theme::Light,
            Appearance::Dark => Theme::Dark,
            Appearance::System => Theme::Auto,
        };
        if let Err(error) = view.0.set_theme(theme) {
            error!("vmux_page: set_theme failed on Windows: {error}");
        }
        let rgba = if transparent {
            (0, 0, 0, 0)
        } else {
            appearance.into()
        };
        if let Err(error) = view.0.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Windows: {error}");
        }
        Self
    }
}
