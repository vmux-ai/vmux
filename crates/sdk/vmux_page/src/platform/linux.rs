use std::borrow::Cow;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

use bevy_app::{App, Plugin, PostUpdate};
use bevy_ecs::prelude::IntoScheduleConfigs;
use bevy_ecs::system::NonSendMarker;
use gtk::gdk;
use tracing::error;
use wry::{Error as WryError, WebView, WebViewBuilder};

#[cfg(any(feature = "hot-reload", native_host))]
use super::RegularReadFlags;
#[cfg(any(feature = "hot-reload", native_host))]
use super::unix::UnixRegularReadFlags;
use super::{
    ConfiguredWebViewBuilder, FinalizedWebView, NormalizedWebViewUrl, PlatformContext,
    PlatformDocumentUrl, WebViewAppearance, WebViewReload, WebViewRuntimeReady,
};
use crate::webview::{Appearance, WryWebViewSet};

pub(crate) const CROSS_HOST_CSP: &str = "";

pub(crate) struct PlatformWebViewPlugin;

impl Plugin for PlatformWebViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            pump_platform_events.in_set(WryWebViewSet::Render),
        );
    }
}

fn pump_platform_events(_: NonSendMarker) {
    if !gtk::is_initialized() {
        return;
    }
    while gtk::events_pending() {
        gtk::main_iteration_do(false);
    }
}

#[cfg(any(feature = "hot-reload", native_host))]
impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        let _ = UnixRegularReadFlags::from(options);
        Self(())
    }
}

impl TryFrom<()> for WebViewRuntimeReady {
    type Error = WryError;

    fn try_from((): ()) -> Result<Self, Self::Error> {
        if gtk::is_initialized() {
            return Ok(Self(()));
        }
        gdk::set_allowed_backends("x11");
        gtk::init()
            .map(|()| Self(()))
            .map_err(|_| WryError::UnsupportedWindowHandle)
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
        Self(document_url.to_string())
    }
}

impl<'a> From<(&'a str, &str)> for NormalizedWebViewUrl<'a> {
    fn from((url, _document_url): (&'a str, &str)) -> Self {
        Self(Cow::Borrowed(url))
    }
}

#[derive(Clone, Copy)]
pub struct LinuxWebView<'a>(pub &'a WebView);

impl From<LinuxWebView<'_>> for Option<wry::Rect> {
    fn from(view: LinuxWebView<'_>) -> Self {
        view.0.bounds().ok()
    }
}

impl From<LinuxWebView<'_>> for WebViewReload {
    fn from(view: LinuxWebView<'_>) -> Self {
        Self(
            view.0
                .reload()
                .inspect_err(|e| error!("vmux_page: reload failed on Linux: {e}"))
                .is_ok(),
        )
    }
}

impl From<(LinuxWebView<'_>, Appearance, bool)> for WebViewAppearance {
    fn from((view, appearance, transparent): (LinuxWebView<'_>, Appearance, bool)) -> Self {
        let rgba = if transparent {
            (0, 0, 0, 0)
        } else {
            appearance.into()
        };
        if let Err(error) = view.0.set_background_color(rgba) {
            error!("vmux_page: set_background_color failed on Linux: {error}");
        }
        Self
    }
}
