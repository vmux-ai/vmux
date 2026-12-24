#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;

use objc2_ui_kit::{UIUserInterfaceStyle, UIView};
use tracing::{error, warn};
use wry::WebViewExtIOS;

use super::PagePlatform;
use crate::webview::{Appearance, SiblingOrder};

#[link(name = "objc2_exception_helper_0_1", kind = "static")]
unsafe extern "C" {}

pub(crate) struct Host;

impl PagePlatform for Host {
    #[cfg(any(feature = "hot-reload", native_host))]
    fn apply_regular_read_flags(options: &mut OpenOptions) {
        super::unix::UnixRegularReadFlags::NOFOLLOW_NONBLOCK.apply(options);
    }
}

pub struct IosWebView<'a>(pub &'a wry::WebView);

impl IosWebView<'_> {
    pub fn reload_ignore_cache(&self) -> bool {
        self.0
            .reload()
            .inspect_err(|e| error!("vmux_page: reload failed on iOS: {e}"))
            .is_ok()
    }

    pub fn bounds(&self) -> Option<wry::Rect> {
        self.0.bounds().ok()
    }

    pub fn order_among_siblings(&self, order: SiblingOrder) {
        let wk = self.0.webview();
        let view: &UIView = &wk;
        let Some(parent) = view.superview() else {
            return;
        };
        let subviews = parent.subviews();
        let occupant = match order {
            SiblingOrder::Front => subviews.lastObject(),
            SiblingOrder::Back => subviews.firstObject(),
        };
        if occupant.is_some_and(|held| std::ptr::eq(&*held, view)) {
            return;
        }
        match order {
            SiblingOrder::Front => parent.bringSubviewToFront(view),
            SiblingOrder::Back => parent.sendSubviewToBack(view),
        }
    }

    pub fn raise_above_layers(&self) {
        let wk = self.0.webview();
        let view: &UIView = &wk;
        view.layer().setZPosition(500.0);
    }

    pub fn set_appearance(&self, appearance: Appearance, _transparent: bool) {
        let style = match appearance {
            Appearance::Light => UIUserInterfaceStyle::Light,
            Appearance::Dark => UIUserInterfaceStyle::Dark,
            Appearance::System => UIUserInterfaceStyle::Unspecified,
        };
        let wk = self.0.webview();
        let view: &UIView = &wk;
        view.setOverrideUserInterfaceStyle(style);
    }

    pub fn take_first_responder(&self) -> bool {
        let wk = self.0.webview();
        let view: &UIView = &wk;
        if view.isFirstResponder() {
            return true;
        }
        let accepted = view.becomeFirstResponder();
        if !accepted {
            warn!("vmux_page: the view refused first responder, this page cannot be typed in");
        }
        accepted
    }
}
