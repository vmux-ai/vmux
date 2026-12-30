use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_page::{
    PlatformWebView, SiblingOrder, WebViewCornerRadius, WebViewFocusRing, WebViewOpacity,
    WebViewPresentationSettled, WebViewSiblingOrder, WryWebView,
};
use wry::dpi::{LogicalPosition, LogicalSize, Position, Size};

use crate::present::{FocusRing, PaneFrame};

pub(super) const SURFACE_SETTLE_TIMEOUT: Duration = Duration::from_millis(500);
pub(super) const SURFACE_SETTLE_RETRY_INTERVAL: Duration = Duration::from_millis(16);

#[derive(Clone, Copy, PartialEq)]
pub(super) enum SurfacePresentation {
    Hidden,
    Visible {
        frame: PaneFrame,
        radius: f64,
        opacity: f32,
        all_corners: bool,
        ring: FocusRing,
        order: Option<SiblingOrder>,
    },
}

impl PartialEq<wry::Rect> for PaneFrame {
    fn eq(&self, bounds: &wry::Rect) -> bool {
        let Position::Logical(position) = bounds.position else {
            return false;
        };
        let Size::Logical(size) = bounds.size else {
            return false;
        };
        (position.x - self.left as f64).abs() <= 1.0
            && (position.y - self.top as f64).abs() <= 1.0
            && (size.width - self.width as f64).abs() <= 1.0
            && (size.height - self.height as f64).abs() <= 1.0
    }
}

#[derive(Clone, Copy)]
pub(super) struct AppliedSurfacePresentation {
    pub(super) generation: u64,
    pub(super) presentation: SurfacePresentation,
    pub(super) settled: bool,
}

impl
    From<(
        Option<Self>,
        &WryWebView,
        u64,
        SurfacePresentation,
        bool,
        bool,
    )> for AppliedSurfacePresentation
{
    fn from(
        (previous, surface, generation, next, same, pending): (
            Option<Self>,
            &WryWebView,
            u64,
            SurfacePresentation,
            bool,
            bool,
        ),
    ) -> Self {
        let native_settled = match next {
            SurfacePresentation::Hidden => true,
            SurfacePresentation::Visible { opacity, .. } => {
                !pending
                    || WebViewPresentationSettled::from((PlatformWebView(&surface.raw), opacity)).0
            }
        };
        let retain_visible = matches!(
            previous,
            Some(Self {
                generation: current,
                presentation: SurfacePresentation::Visible { .. },
                ..
            }) if current == generation
        );
        let settled = if same && previous.is_some_and(|current| current.settled) && native_settled {
            true
        } else {
            match next {
                SurfacePresentation::Hidden => {
                    let _ = surface
                        .raw
                        .set_visible(false)
                        .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
                    true
                }
                SurfacePresentation::Visible {
                    frame,
                    radius,
                    opacity,
                    all_corners,
                    ring,
                    order,
                } => {
                    let native = PlatformWebView(&surface.raw);
                    if !same {
                        let _ = WebViewCornerRadius::from((native, radius, all_corners));
                        let _ = WebViewFocusRing::from((native, ring.width as f64, ring.rgb));
                        let _ = WebViewOpacity::from((native, opacity));
                        if let Some(order) = order {
                            let _ = WebViewSiblingOrder::from((native, order));
                        }
                    }
                    let bounds = wry::Rect {
                        position: LogicalPosition::new(frame.left, frame.top).into(),
                        size: LogicalSize::new(frame.width, frame.height).into(),
                    };
                    if !Option::<wry::Rect>::from(native).is_some_and(|rect| frame == rect) {
                        let _ = surface
                            .raw
                            .set_bounds(bounds)
                            .inspect_err(|e| error!("vmux_page: set_bounds failed: {e}"));
                    }
                    let settled =
                        Option::<wry::Rect>::from(native).is_some_and(|rect| frame == rect);
                    let _ = surface
                        .raw
                        .set_visible(settled || retain_visible)
                        .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
                    settled && (!pending || WebViewPresentationSettled::from((native, opacity)).0)
                }
            }
        };
        Self {
            generation,
            presentation: next,
            settled,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CachedNativeFrame {
    pub(super) generation: u64,
    pub(super) navigation_revision: u64,
    pub(super) frame: PaneFrame,
}

impl PartialEq<(u64, u64, SurfacePresentation, Option<wry::Rect>)> for CachedNativeFrame {
    fn eq(
        &self,
        &(generation, navigation_revision, presentation, bounds): &(
            u64,
            u64,
            SurfacePresentation,
            Option<wry::Rect>,
        ),
    ) -> bool {
        let SurfacePresentation::Visible { frame, opacity, .. } = presentation else {
            return false;
        };
        self.generation == generation
            && self.navigation_revision == navigation_revision
            && self.frame == frame
            && opacity == 1.0
            && bounds.is_some_and(|rect| frame == rect)
    }
}

#[derive(Component, Default)]
pub(super) struct SurfaceHistory {
    pub(super) applied: Option<AppliedSurfacePresentation>,
    pub(super) cached: Option<CachedNativeFrame>,
    pub(super) attempt: Option<SurfaceSettleAttempt>,
}

#[derive(Clone, Copy)]
pub(super) struct SurfaceSettleAttempt {
    pub(super) generation: u64,
    pub(super) presentation: SurfacePresentation,
    pub(super) started: Instant,
}

pub(super) struct SurfaceSettleDeadline;
