use std::borrow::Cow;
use std::cell::OnceCell;
#[cfg(any(feature = "hot-reload", native_host))]
use std::fs::OpenOptions;
use std::ptr;

use bevy_app::{App, Plugin};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSAutoresizingMaskOptions, NSColor, NSView, NSWindowOrderingMode,
};
use objc2_quartz_core::CACornerMask;
#[allow(deprecated)]
use objc2_web_kit::WKProcessPool;
use objc2_web_kit::WKWebViewConfiguration;
use tracing::{error, warn};
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{Error as WryError, WebView, WebViewBuilder, WebViewBuilderExtMacos, WebViewExtMacOS};

#[cfg(any(feature = "hot-reload", native_host))]
use super::RegularReadFlags;
#[cfg(any(feature = "hot-reload", native_host))]
use super::unix::UnixRegularReadFlags;
use super::{
    ConfiguredWebViewBuilder, FinalizedWebView, NormalizedWebViewUrl, PlatformDocumentUrl,
    WebViewRuntimeReady,
};
use crate::webview::{Appearance, SiblingOrder};

#[link(name = "objc2_exception_helper_0_1", kind = "static")]
unsafe extern "C" {}

pub(crate) const CROSS_HOST_CSP: &str = "";

#[derive(Default)]
pub(crate) struct PlatformContext {
    #[allow(deprecated)]
    pool: OnceCell<Retained<WKProcessPool>>,
}

pub(crate) struct PlatformWebViewPlugin;

impl Plugin for PlatformWebViewPlugin {
    fn build(&self, _app: &mut App) {}
}

#[cfg(any(feature = "hot-reload", native_host))]
impl From<&mut OpenOptions> for RegularReadFlags {
    fn from(options: &mut OpenOptions) -> Self {
        UnixRegularReadFlags::NOFOLLOW_NONBLOCK.apply(options);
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
    #[allow(deprecated)]
    fn from((builder, context): (WebViewBuilder<'static>, &PlatformContext)) -> Self {
        let Some(marker) = MainThreadMarker::new() else {
            return Self(builder);
        };
        let config = unsafe { WKWebViewConfiguration::new(marker) };
        let shared = context
            .pool
            .get_or_init(|| unsafe { WKProcessPool::new(marker) });
        unsafe { config.setProcessPool(shared) };
        Self(builder.with_webview_configuration(config))
    }
}

impl From<&WebView> for FinalizedWebView {
    fn from(raw: &WebView) -> Self {
        unsafe { raw.webview().setAllowsLinkPreview(false) };
        MacosWebView(raw).anchor_native_frame();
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

pub struct MacosWebView<'a>(pub &'a WebView);

impl MacosWebView<'_> {
    pub fn reload_ignore_cache(&self) -> bool {
        unsafe { self.0.webview().reloadFromOrigin().is_some() }
    }

    pub fn presentation_settled(&self, expected_opacity: f32) -> bool {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        if view.window().is_none() || view.isHidden() {
            return false;
        }
        let Some(layer) = view.layer() else {
            return false;
        };
        let Some(presented) = (unsafe { layer.presentationLayer() }) else {
            return false;
        };
        let model = layer.frame();
        let actual = presented.frame();
        PresentedLayer {
            frame: [
                actual.origin.x,
                actual.origin.y,
                actual.size.width,
                actual.size.height,
            ],
            opacity: presented.opacity(),
        }
        .matches(PresentedLayer {
            frame: [
                model.origin.x,
                model.origin.y,
                model.size.width,
                model.size.height,
            ],
            opacity: expected_opacity,
        })
    }

    pub fn bounds(&self) -> Option<wry::Rect> {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        let parent = unsafe { view.superview() }?;
        let frame = view.frame();
        let top = if parent.isFlipped() {
            frame.origin.y
        } else {
            parent.frame().size.height - frame.origin.y - frame.size.height
        };
        Some(wry::Rect {
            position: LogicalPosition::new(frame.origin.x, top).into(),
            size: LogicalSize::new(frame.size.width, frame.size.height).into(),
        })
    }

    pub fn set_opacity(&self, opacity: f32) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            return;
        };
        layer.setOpacity(opacity.clamp(0.0, 1.0));
    }

    pub fn order_among_siblings(&self, order: SiblingOrder) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        let Some(parent) = (unsafe { view.superview() }) else {
            return;
        };
        let subviews = parent.subviews();
        let occupant = match order {
            SiblingOrder::Front => subviews.lastObject(),
            SiblingOrder::Back => subviews.firstObject(),
        };
        if occupant.is_some_and(|held| ptr::eq(&*held, view)) {
            return;
        }
        let mode = match order {
            SiblingOrder::Front => NSWindowOrderingMode::Above,
            SiblingOrder::Back => NSWindowOrderingMode::Below,
        };
        parent.addSubview_positioned_relativeTo(view, mode, None);
    }

    pub fn raise_above_layers(&self) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            error!("vmux_page: the view has no layer, it will paint under its siblings");
            return;
        };
        layer.setZPosition(500.0);
    }

    pub fn set_corner_radius(&self, radius: f64, all_corners: bool) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            warn!("vmux_page: the view has no layer, its corners will stay square");
            return;
        };
        let all = CACornerMask::LayerMinXMinYCorner
            | CACornerMask::LayerMaxXMinYCorner
            | CACornerMask::LayerMinXMaxYCorner
            | CACornerMask::LayerMaxXMaxYCorner;
        let bottom = if view.isFlipped() {
            CACornerMask::LayerMinXMaxYCorner | CACornerMask::LayerMaxXMaxYCorner
        } else {
            CACornerMask::LayerMinXMinYCorner | CACornerMask::LayerMaxXMinYCorner
        };
        layer.setCornerRadius(radius.max(0.0));
        layer.setMasksToBounds(true);
        layer.setMaskedCorners(if all_corners { all } else { bottom });
    }

    pub fn set_focus_ring(&self, width: f64, color_rgb: [f32; 3]) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            warn!("vmux_page: the view has no layer, it cannot show a focus ring");
            return;
        };
        layer.setBorderWidth(width.max(0.0));
        if width <= 0.0 {
            return;
        }
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(
            color_rgb[0].clamp(0.0, 1.0) as f64,
            color_rgb[1].clamp(0.0, 1.0) as f64,
            color_rgb[2].clamp(0.0, 1.0) as f64,
            1.0,
        );
        layer.setBorderColor(Some(&color.CGColor()));
    }

    pub fn set_appearance(&self, appearance: Appearance, transparent: bool) {
        let named = match appearance {
            Appearance::Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
            Appearance::Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
            Appearance::System => None,
        };
        let wk = self.0.webview();
        let view: &NSView = &wk;
        view.setAppearance(named.as_deref());
        self.apply_surface_background(appearance, transparent);
    }

    pub fn take_first_responder(&self) -> bool {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        let Some(window) = view.window() else {
            return false;
        };
        let holds_it = window
            .firstResponder()
            .is_some_and(|current| ptr::eq(&*current as *const _ as *const NSView, view));
        if holds_it {
            return true;
        }
        let accepted = window.makeFirstResponder(Some(view));
        if !accepted {
            warn!("vmux_page: the window refused first responder, this page cannot be typed in");
        }
        accepted
    }

    fn apply_surface_background(&self, appearance: Appearance, transparent: bool) {
        let wk = self.0.webview();
        let (red, green, blue, alpha) = appearance.surface_rgba(transparent);
        let color = NSColor::colorWithSRGBRed_green_blue_alpha(
            red as f64 / 255.0,
            green as f64 / 255.0,
            blue as f64 / 255.0,
            alpha as f64 / 255.0,
        );
        unsafe { wk.setUnderPageBackgroundColor(Some(&color)) };
        let view: &NSView = &wk;
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setOpaque(!transparent);
            layer.setBackgroundColor(Some(&color.CGColor()));
        }
    }

    fn anchor_native_frame(&self) {
        let wk = self.0.webview();
        let view: &NSView = &wk;
        let Some(parent) = (unsafe { view.superview() }) else {
            return;
        };
        let mask = if parent.isFlipped() {
            NSAutoresizingMaskOptions::ViewMaxYMargin
        } else {
            NSAutoresizingMaskOptions::ViewMinYMargin
        };
        view.setAutoresizingMask(mask);
    }
}

struct PresentedLayer {
    frame: [f64; 4],
    opacity: f32,
}

impl PresentedLayer {
    fn matches(&self, expected: Self) -> bool {
        for (actual, expected) in self.frame.iter().zip(expected.frame) {
            if (*actual - expected).abs() > 1.0 || !actual.is_finite() {
                return false;
            }
        }
        (self.opacity - expected.opacity).abs() <= 0.001
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;

    #[test]
    fn native_presentation_must_match_the_requested_frame_and_fade_phase() {
        for (actual, expected, settled) in [
            (0.0, 1.0, false),
            (0.0, 0.0, true),
            (1.0, 1.0, true),
            (0.5, 1.0, false),
        ] {
            assert_eq!(
                PresentedLayer {
                    frame: [0.0, 0.0, 800.0, 600.0],
                    opacity: actual
                }
                .matches(PresentedLayer {
                    frame: [0.0, 0.0, 800.0, 600.0],
                    opacity: expected
                }),
                settled
            );
        }
        assert!(
            !PresentedLayer {
                frame: [0.0, 0.0, 800.0, 600.0],
                opacity: 1.0
            }
            .matches(PresentedLayer {
                frame: [20.0, 0.0, 800.0, 600.0],
                opacity: 1.0
            })
        );
    }
}
