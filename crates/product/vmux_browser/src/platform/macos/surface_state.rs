use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use vmux_page::{PlatformWebView, SiblingOrder, WryWebView};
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

impl SurfacePresentation {
    pub(super) fn frame_matches(frame: PaneFrame, bounds: Option<wry::Rect>) -> bool {
        let Some(bounds) = bounds else {
            return false;
        };
        let Position::Logical(position) = bounds.position else {
            return false;
        };
        let Size::Logical(size) = bounds.size else {
            return false;
        };
        (position.x - frame.left as f64).abs() <= 1.0
            && (position.y - frame.top as f64).abs() <= 1.0
            && (size.width - frame.width as f64).abs() <= 1.0
            && (size.height - frame.height as f64).abs() <= 1.0
    }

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
                    position: LogicalPosition::new(frame.left, frame.top).into(),
                    size: LogicalSize::new(frame.width, frame.height).into(),
                };
                let native = PlatformWebView(&surface.raw);
                if !Self::frame_matches(frame, native.bounds()) {
                    let _ = surface
                        .raw
                        .set_bounds(bounds)
                        .inspect_err(|e| error!("vmux_page: set_bounds failed: {e}"));
                }
                let settled = Self::frame_matches(frame, native.bounds());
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

#[derive(Clone, Copy)]
pub(super) struct AppliedSurfacePresentation {
    pub(super) generation: u64,
    pub(super) presentation: SurfacePresentation,
    pub(super) settled: bool,
}

impl AppliedSurfacePresentation {
    pub(super) fn apply_next(
        previous: Option<Self>,
        surface: &WryWebView,
        generation: u64,
        next: SurfacePresentation,
        same: bool,
        pending: bool,
    ) -> Self {
        let native_settled = match next {
            SurfacePresentation::Hidden => true,
            SurfacePresentation::Visible { opacity, .. } => {
                !pending || PlatformWebView(&surface.raw).presentation_settled(opacity)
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
        } else if same {
            next.settle(surface, retain_visible, pending)
        } else {
            next.apply(surface, retain_visible, pending)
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
            && SurfacePresentation::frame_matches(frame, bounds)
    }

    pub(super) fn is_remembered(
        cached: Option<Self>,
        generation: u64,
        navigation_revision: u64,
        presentation: SurfacePresentation,
    ) -> bool {
        match presentation {
            SurfacePresentation::Visible {
                frame,
                opacity: 1.0,
                ..
            } => cached
                .is_some_and(|entry| entry.matches_frame(generation, navigation_revision, frame)),
            _ => true,
        }
    }

    pub(super) fn remember(
        cached: &mut Option<Self>,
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
            && cached
                .is_some_and(|entry| entry.matches_frame(generation, navigation_revision, frame))
        {
            return;
        }
        if opacity != 1.0 || !SurfacePresentation::frame_matches(frame, bounds) || !native_settled {
            return;
        }
        *cached = Some(Self {
            generation,
            navigation_revision,
            frame,
        });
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
    started: Instant,
}

impl SurfaceSettleAttempt {
    pub(super) fn should_retry(
        attempt: &mut Option<Self>,
        generation: u64,
        presentation: SurfacePresentation,
        now: Instant,
    ) -> bool {
        match attempt.as_mut() {
            Some(current)
                if current.generation == generation && current.presentation == presentation =>
            {
                now.saturating_duration_since(current.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                *attempt = Some(Self {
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
