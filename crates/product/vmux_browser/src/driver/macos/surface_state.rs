use bevy::prelude::*;
use vmux_page::{PlatformWebView, SiblingOrder, WryWebView};

use crate::present::{FocusRing, PaneFrame};

pub(super) const SURFACE_SETTLE_TIMEOUT: std::time::Duration =
    std::time::Duration::from_millis(500);
pub(super) const SURFACE_SETTLE_RETRY_INTERVAL: std::time::Duration =
    std::time::Duration::from_millis(16);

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

impl SurfacePresentation {
    pub(super) fn settle(self, surface: &WryWebView, retain_visible: bool, pending: bool) -> bool {
        match self {
            Self::Hidden => {
                let _ = surface
                    .raw
                    .set_visible(false)
                    .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
                true
            }
            Self::Visible { frame, opacity, .. } => {
                let bounds = wry::Rect {
                    position: wry::dpi::LogicalPosition::new(frame.left, frame.top).into(),
                    size: wry::dpi::LogicalSize::new(frame.width, frame.height).into(),
                };
                let native = PlatformWebView(&surface.raw);
                if !PaneFrameOps(&frame).matches(native.bounds()) {
                    let _ = surface
                        .raw
                        .set_bounds(bounds)
                        .inspect_err(|e| error!("vmux_page: set_bounds failed: {e}"));
                }
                let settled = PaneFrameOps(&frame).matches(native.bounds());
                let _ = surface
                    .raw
                    .set_visible(settled || retain_visible)
                    .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
                settled && (!pending || native.presentation_settled(opacity))
            }
        }
    }

    pub(super) fn apply(self, surface: &WryWebView, retain_visible: bool, pending: bool) -> bool {
        match self {
            Self::Hidden => {
                let _ = surface
                    .raw
                    .set_visible(false)
                    .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
                true
            }
            Self::Visible {
                frame,
                radius,
                opacity,
                all_corners,
                ring,
                order,
            } => {
                let native = PlatformWebView(&surface.raw);
                native.set_corner_radius(radius, all_corners);
                native.set_focus_ring(ring.width as f64, ring.rgb);
                native.set_opacity(opacity);
                if let Some(order) = order {
                    native.order_among_siblings(order);
                }
                Self::Visible {
                    frame,
                    radius,
                    opacity,
                    all_corners,
                    ring,
                    order,
                }
                .settle(surface, retain_visible, pending)
            }
        }
    }
}

pub(super) struct PaneFrameOps<'a>(pub(super) &'a PaneFrame);

impl PaneFrameOps<'_> {
    pub(super) fn matches(&self, bounds: Option<wry::Rect>) -> bool {
        let Some(bounds) = bounds else {
            return false;
        };
        let wry::dpi::Position::Logical(position) = bounds.position else {
            return false;
        };
        let wry::dpi::Size::Logical(size) = bounds.size else {
            return false;
        };
        Self::near(position.x, self.0.left)
            && Self::near(position.y, self.0.top)
            && Self::near(size.width, self.0.width)
            && Self::near(size.height, self.0.height)
    }

    fn near(actual: f64, expected: f32) -> bool {
        (actual - expected as f64).abs() <= 1.0
    }
}

#[derive(Clone, Copy)]
pub(super) struct AppliedSurfacePresentation {
    pub(super) generation: u64,
    pub(super) presentation: SurfacePresentation,
    pub(super) settled: bool,
}

#[derive(Clone, Copy)]
pub(super) struct CachedNativeFrame {
    pub(super) generation: u64,
    pub(super) navigation_revision: u64,
    pub(super) frame: PaneFrame,
}

impl CachedNativeFrame {
    fn matches_frame(self, generation: u64, navigation_revision: u64, frame: PaneFrame) -> bool {
        self.generation == generation
            && self.navigation_revision == navigation_revision
            && self.frame == frame
    }

    pub(super) fn matches(
        self,
        generation: u64,
        navigation_revision: u64,
        presentation: SurfacePresentation,
        bounds: Option<wry::Rect>,
    ) -> bool {
        let SurfacePresentation::Visible { frame, opacity, .. } = presentation else {
            return false;
        };
        self.matches_frame(generation, navigation_revision, frame)
            && opacity == 1.0
            && PaneFrameOps(&frame).matches(bounds)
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
    generation: u64,
    presentation: SurfacePresentation,
    started: std::time::Instant,
}

pub(super) struct SurfaceHistoryOps<'a>(pub(super) &'a SurfaceHistory);

impl SurfaceHistoryOps<'_> {
    pub(super) fn remembered(
        &self,
        generation: u64,
        navigation_revision: u64,
        presentation: SurfacePresentation,
    ) -> bool {
        match presentation {
            SurfacePresentation::Visible {
                frame,
                opacity: 1.0,
                ..
            } => self
                .0
                .cached
                .is_some_and(|cached| cached.matches_frame(generation, navigation_revision, frame)),
            _ => true,
        }
    }

    pub(super) fn matches(&self, generation: u64, presentation: SurfacePresentation) -> bool {
        self.0.applied.is_some_and(|current| {
            current.generation == generation && current.presentation == presentation
        })
    }
}

pub(super) struct SurfaceHistoryMut<'a>(pub(super) &'a mut SurfaceHistory);

impl SurfaceHistoryMut<'_> {
    pub(super) fn record(self, generation: u64, presentation: SurfacePresentation, settled: bool) {
        self.0.applied = Some(AppliedSurfacePresentation {
            generation,
            presentation,
            settled,
        });
    }

    pub(super) fn remember(
        self,
        generation: u64,
        navigation_revision: u64,
        presentation: SurfacePresentation,
        bounds: Option<wry::Rect>,
        native_settled: bool,
    ) {
        let SurfacePresentation::Visible { frame, opacity, .. } = presentation else {
            return;
        };
        if opacity == 1.0
            && self
                .0
                .cached
                .is_some_and(|cached| cached.matches_frame(generation, navigation_revision, frame))
        {
            return;
        }
        if opacity != 1.0 || !PaneFrameOps(&frame).matches(bounds) || !native_settled {
            return;
        }
        self.0.cached = Some(CachedNativeFrame {
            generation,
            navigation_revision,
            frame,
        });
    }

    pub(super) fn retry(
        self,
        generation: u64,
        presentation: SurfacePresentation,
        now: std::time::Instant,
    ) -> bool {
        match self.0.attempt.as_mut() {
            Some(attempt)
                if attempt.generation == generation && attempt.presentation == presentation =>
            {
                now.saturating_duration_since(attempt.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                self.0.attempt = Some(SurfaceSettleAttempt {
                    generation,
                    presentation,
                    started: now,
                });
                true
            }
        }
    }
}

pub(super) struct SurfaceSettleDeadline;
