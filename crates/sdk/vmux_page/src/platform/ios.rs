use std::borrow::Cow;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;
use std::ptr;

use bevy_app::{App, Plugin};
use objc2_ui_kit::{UIUserInterfaceStyle, UIView};
use tracing::{error, warn};
use wry::{Error as WryError, WebView, WebViewBuilder, WebViewExtIOS};

#[cfg(any(feature = "hot-reload", native_host))]
use super::RegularReadFlags;
#[cfg(any(feature = "hot-reload", native_host))]
use super::unix::UnixRegularReadFlags;
use super::{
    ConfiguredWebViewBuilder, FinalizedWebView, NormalizedWebViewUrl, PlatformContext,
    PlatformDocumentUrl, WebViewAppearance, WebViewFocus, WebViewReload, WebViewRuntimeReady,
    WebViewSiblingOrder,
};
use crate::webview::{Appearance, SiblingOrder};

#[link(name = "objc2_exception_helper_0_1", kind = "static")]
unsafe extern "C" {}

pub(crate) const CROSS_HOST_CSP: &str = "";

pub(crate) struct PlatformWebViewPlugin;

impl Plugin for PlatformWebViewPlugin {
    fn build(&self, _app: &mut App) {}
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
        Self(document_url.to_string())
    }
}

impl<'a> From<(&'a str, &str)> for NormalizedWebViewUrl<'a> {
    fn from((url, _document_url): (&'a str, &str)) -> Self {
        Self(Cow::Borrowed(url))
    }
}

#[derive(Clone, Copy)]
pub struct IosWebView<'a>(pub &'a WebView);

impl From<IosWebView<'_>> for Option<wry::Rect> {
    fn from(view: IosWebView<'_>) -> Self {
        view.0.bounds().ok()
    }
}

impl From<IosWebView<'_>> for () {
    fn from(view: IosWebView<'_>) -> Self {
        let wk = view.0.webview();
        let view: &UIView = &wk;
        view.layer().setZPosition(500.0);
    }
}

impl From<IosWebView<'_>> for WebViewReload {
    fn from(view: IosWebView<'_>) -> Self {
        Self(
            view.0
                .reload()
                .inspect_err(|e| error!("vmux_page: reload failed on iOS: {e}"))
                .is_ok(),
        )
    }
}

impl From<(IosWebView<'_>, SiblingOrder)> for WebViewSiblingOrder {
    fn from((view, order): (IosWebView<'_>, SiblingOrder)) -> Self {
        let wk = view.0.webview();
        let view: &UIView = &wk;
        let Some(parent) = view.superview() else {
            return Self;
        };
        let subviews = parent.subviews();
        let occupant = match order {
            SiblingOrder::Front => subviews.lastObject(),
            SiblingOrder::Back => subviews.firstObject(),
        };
        if occupant.is_some_and(|held| ptr::eq(&*held, view)) {
            return Self;
        }
        match order {
            SiblingOrder::Front => parent.bringSubviewToFront(view),
            SiblingOrder::Back => parent.sendSubviewToBack(view),
        }
        Self
    }
}

impl From<(IosWebView<'_>, Appearance, bool)> for WebViewAppearance {
    fn from((view, appearance, _transparent): (IosWebView<'_>, Appearance, bool)) -> Self {
        let style = match appearance {
            Appearance::Light => UIUserInterfaceStyle::Light,
            Appearance::Dark => UIUserInterfaceStyle::Dark,
            Appearance::System => UIUserInterfaceStyle::Unspecified,
        };
        let wk = view.0.webview();
        let view: &UIView = &wk;
        view.setOverrideUserInterfaceStyle(style);
        Self
    }
}

impl From<IosWebView<'_>> for WebViewFocus {
    fn from(view: IosWebView<'_>) -> Self {
        let wk = view.0.webview();
        let view: &UIView = &wk;
        if view.isFirstResponder() {
            return Self(true);
        }
        let accepted = view.becomeFirstResponder();
        if !accepted {
            warn!("vmux_page: the view refused first responder, this page cannot be typed in");
        }
        Self(accepted)
    }
}
