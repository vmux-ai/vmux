use std::sync::{Arc, Condvar, Mutex};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use vmux_page::{SiblingOrder, WebView};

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
    pub(super) fn settle(self, surface: &WebView, retain_visible: bool, pending: bool) -> bool {
        match self {
            Self::Hidden => {
                surface.set_visible(false);
                true
            }
            Self::Visible { frame, opacity, .. } => {
                let bounds = wry::Rect {
                    position: wry::dpi::LogicalPosition::new(frame.left, frame.top).into(),
                    size: wry::dpi::LogicalSize::new(frame.width, frame.height).into(),
                };
                if !frame.matches(surface.bounds()) {
                    surface.set_bounds(bounds);
                }
                let settled = frame.matches(surface.bounds());
                surface.set_visible(settled || retain_visible);
                settled && (!pending || surface.presentation_settled(opacity))
            }
        }
    }

    pub(super) fn apply(self, surface: &WebView, retain_visible: bool, pending: bool) -> bool {
        match self {
            Self::Hidden => {
                surface.set_visible(false);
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
                surface.set_corner_radius(radius, all_corners);
                surface.set_focus_ring(ring.width as f64, ring.rgb);
                surface.set_opacity(opacity);
                if let Some(order) = order {
                    surface.order_among_siblings(order);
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

impl PaneFrame {
    pub(super) fn matches(self, bounds: Option<wry::Rect>) -> bool {
        let Some(bounds) = bounds else {
            return false;
        };
        let wry::dpi::Position::Logical(position) = bounds.position else {
            return false;
        };
        let wry::dpi::Size::Logical(size) = bounds.size else {
            return false;
        };
        Self::near(position.x, self.left)
            && Self::near(position.y, self.top)
            && Self::near(size.width, self.width)
            && Self::near(size.height, self.height)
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
            && frame.matches(bounds)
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

impl SurfaceHistory {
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
                .cached
                .is_some_and(|cached| cached.matches_frame(generation, navigation_revision, frame)),
            _ => true,
        }
    }

    pub(super) fn record(
        &mut self,
        generation: u64,
        presentation: SurfacePresentation,
        settled: bool,
    ) {
        self.applied = Some(AppliedSurfacePresentation {
            generation,
            presentation,
            settled,
        });
    }

    pub(super) fn matches(&self, generation: u64, presentation: SurfacePresentation) -> bool {
        self.applied.is_some_and(|current| {
            current.generation == generation && current.presentation == presentation
        })
    }

    pub(super) fn remember(
        &mut self,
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
                .cached
                .is_some_and(|cached| cached.matches_frame(generation, navigation_revision, frame))
        {
            return;
        }
        if opacity != 1.0 || !frame.matches(bounds) || !native_settled {
            return;
        }
        self.cached = Some(CachedNativeFrame {
            generation,
            navigation_revision,
            frame,
        });
    }

    pub(super) fn retry(
        &mut self,
        generation: u64,
        presentation: SurfacePresentation,
        now: std::time::Instant,
    ) -> bool {
        match self.attempt.as_mut() {
            Some(attempt)
                if attempt.generation == generation && attempt.presentation == presentation =>
            {
                now.saturating_duration_since(attempt.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                self.attempt = Some(SurfaceSettleAttempt {
                    generation,
                    presentation,
                    started: now,
                });
                true
            }
        }
    }
}

#[derive(Message)]
pub(super) struct SurfaceWakeRequested {
    pub(super) deadline: std::time::Instant,
}

#[derive(Resource, Default)]
pub(super) struct SurfaceSettleWake {
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub(super) shared: Arc<(Mutex<SurfaceSettleWakeState>, Condvar)>,
}

#[derive(Default)]
pub(super) struct SurfaceSettleWakeState {
    pub(super) deadline: Option<std::time::Instant>,
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
    stopping: bool,
}

impl SurfaceSettleWake {
    pub(super) fn schedule(
        &self,
        deadline: std::time::Instant,
        proxy: Option<&EventLoopProxyWrapper>,
    ) {
        let Some(proxy) = proxy else {
            return;
        };
        {
            let (state, wake) = &*self.shared;
            let mut state = state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.stopping || state.deadline.is_some_and(|current| current <= deadline) {
                return;
            }
            state.deadline = Some(deadline);
            state.proxy = Some((**proxy).clone());
            wake.notify_one();
        }
        self.start();
    }

    pub(super) fn start(&self) {
        let mut worker = self
            .worker
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if worker.is_none() {
            let shared = self.shared.clone();
            *worker = Some(std::thread::spawn(move || Self::run(shared)));
        }
    }

    fn run(shared: Arc<(Mutex<SurfaceSettleWakeState>, Condvar)>) {
        let (state, wake) = &*shared;
        let mut state = state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        loop {
            if state.stopping {
                return;
            }
            let Some(deadline) = state.deadline else {
                state = wake
                    .wait(state)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                continue;
            };
            let delay = deadline.saturating_duration_since(std::time::Instant::now());
            if !delay.is_zero() {
                let (next, timeout) = wake
                    .wait_timeout(state, delay)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next;
                if !timeout.timed_out() || state.deadline != Some(deadline) {
                    continue;
                }
            }
            state.deadline = None;
            let proxy = state.proxy.clone();
            drop(state);
            if let Some(proxy) = proxy {
                let _ = proxy.send_event(WinitUserEvent::WakeUp);
            }
            state = shared
                .0
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }
}

impl Drop for SurfaceSettleWake {
    fn drop(&mut self) {
        {
            let (state, wake) = &*self.shared;
            let mut state = state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.stopping = true;
            state.deadline = None;
            state.proxy = None;
            wake.notify_one();
        }
        let worker = self
            .worker
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}
