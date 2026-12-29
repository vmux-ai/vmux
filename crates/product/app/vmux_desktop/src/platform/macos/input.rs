use std::ptr::{self, NonNull};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use objc2::MainThreadMarker;
use objc2::runtime::{AnyClass, NSObjectProtocol};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventPhase, NSEventType, NSWindow};
use tokio::sync::Notify;
use tokio::time;
use vmux_api::input::KeyModifiers;
use vmux_browser::{
    WindowedPageChanged, WindowedPageEdgeContains, WindowedPageFrames, WindowedPagePointQuery,
};
use vmux_cef::core::prelude::MessageLoopWake;
use vmux_ecs::time::Clock;
use vmux_input::{
    NativeWheelInput, PointerButtons, PointerInbox, PointerInput, WheelInbox, WheelPhase,
};
use vmux_layout::pane::RESIZE_GRIP_MINIMUM_WIDTH;

use super::window_input::WindowInputInbox;
use super::window_interaction::WindowTitlebarGesture;

#[derive(Clone)]
pub(super) struct WakeThrottle {
    pending_interval_ns: Arc<AtomicU64>,
    notify: Arc<Notify>,
}

impl WakeThrottle {
    pub(super) fn spawn(
        runtime: &vmux_ecs::TokioRuntime,
        callback: impl Fn() + Send + 'static,
    ) -> Self {
        let pending_interval_ns = Arc::new(AtomicU64::new(u64::MAX));
        let task_pending_interval_ns = Arc::clone(&pending_interval_ns);
        let notify = Arc::new(Notify::new());
        let task_notify = Arc::clone(&notify);
        runtime.handle.spawn(async move {
            let mut last_fire: Option<Instant> = None;
            loop {
                task_notify.notified().await;
                let mut interval_ns = task_pending_interval_ns.swap(u64::MAX, Ordering::AcqRel);
                if interval_ns == u64::MAX {
                    continue;
                }
                loop {
                    let interval = Duration::from_nanos(interval_ns);
                    if let Some(last) = last_fire {
                        let elapsed = Clock::real().now().saturating_duration_since(last);
                        if elapsed < interval
                            && time::timeout(interval - elapsed, task_notify.notified())
                                .await
                                .is_ok()
                        {
                            interval_ns = interval_ns
                                .min(task_pending_interval_ns.swap(u64::MAX, Ordering::AcqRel));
                            continue;
                        }
                    }
                    callback();
                    last_fire = Some(Clock::real().now());
                    interval_ns = task_pending_interval_ns.swap(u64::MAX, Ordering::AcqRel);
                    if interval_ns == u64::MAX {
                        break;
                    }
                }
            }
        });
        Self {
            pending_interval_ns,
            notify,
        }
    }

    pub(super) fn request(&self, min_interval: Duration) {
        let min_interval = min_interval.as_nanos().min(u64::MAX as u128) as u64;
        self.pending_interval_ns
            .fetch_min(min_interval, Ordering::Relaxed);
        self.notify.notify_one();
    }
}

pub(super) struct InputWake {
    pub(super) windowed_frames: WindowedPageFrames,
    pub(super) throttle: WakeThrottle,
}

impl InputWake {
    pub(super) const MOUSE_MOVE_WAKE_INTERVAL: Duration = Duration::from_millis(33);
    const MOUSE_DRAG_WAKE_INTERVAL: Duration = Duration::from_millis(16);

    fn event_window_is_key(event: &NSEvent) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        event.window(mtm).is_some_and(|window| window.isKeyWindow())
    }

    fn notify(
        &self,
        event: &NSEvent,
        windows: &WindowInputInbox,
        source: Entity,
        previous: Option<Vec2>,
        position: Option<Vec2>,
        native_webview: bool,
        motion: bool,
    ) {
        let event_type = event.r#type();
        let page_changed = match (previous, position) {
            (Some(previous), Some(position)) => bool::from(WindowedPageChanged {
                mailbox: &self.windowed_frames.0,
                previous,
                current: position,
            }),
            _ => false,
        };
        let scale = MainThreadMarker::new()
            .and_then(|marker| event.window(marker))
            .map_or(1.0, |window| window.backingScaleFactor() as f32);
        let near_edge = position.is_some_and(|position| {
            bool::from(WindowedPageEdgeContains {
                mailbox: &self.windowed_frames.0,
                point: position,
                margin: RESIZE_GRIP_MINIMUM_WIDTH * scale * 0.5,
            })
        });
        let over_grip = position.is_some_and(|position| windows.grip_inside(source, position));
        let sampled = position.is_some_and(|position| {
            bool::from(WindowedPagePointQuery(
                &self.windowed_frames.0,
                position.x,
                position.y,
            ))
        });
        if motion {
            let interval = if event_type == NSEventType::MouseMoved {
                Self::MOUSE_MOVE_WAKE_INTERVAL
            } else {
                Self::MOUSE_DRAG_WAKE_INTERVAL
            };
            if WindowTitlebarGesture::motion_should_wake(
                event_type != NSEventType::MouseMoved,
                sampled,
                windows.was_windowed(source),
                Self::event_window_is_key(event),
                page_changed,
            ) || near_edge
                || over_grip
            {
                self.throttle.request(interval);
            }
        } else if event_type == NSEventType::ScrollWheel {
            if WindowTitlebarGesture::scroll_should_wake(
                windows.layout_inside(source),
                sampled,
                native_webview,
            ) {
                self.throttle.request(Self::MOUSE_DRAG_WAKE_INTERVAL);
            }
        } else {
            self.throttle.request(Self::MOUSE_DRAG_WAKE_INTERVAL);
        }
    }
}

pub(super) struct PointerMonitor(pub(super) PointerInbox);

impl PointerMonitor {
    pub(super) fn mouse_buttons() -> PointerButtons {
        let pressed = NSEvent::pressedMouseButtons();
        PointerButtons {
            left: pressed & 1 != 0,
            right: pressed & (1 << 1) != 0,
            middle: pressed & (1 << 2) != 0,
        }
    }

    fn origin(&self, event: &NSEvent) -> Option<(Entity, bool)> {
        let native_window = MainThreadMarker::new().and_then(|mtm| event.window(mtm));
        let direct = native_window
            .as_ref()
            .and_then(|window| self.0.0.source((&**window as *const NSWindow) as isize));
        let mut source = direct;
        let mut parent = native_window;
        for _ in 0..8 {
            if source.is_some() {
                break;
            }
            let window = parent?;
            parent = window.parentWindow();
            source = parent
                .as_ref()
                .and_then(|window| self.0.0.source((&**window as *const NSWindow) as isize));
        }
        source.map(|source| (source, direct.is_some()))
    }

    fn record(&self, event: &NSEvent, source: Entity, position: Option<Vec2>, token: u64) -> bool {
        let event_type = event.r#type();
        let motion = matches!(
            event_type,
            NSEventType::MouseMoved
                | NSEventType::LeftMouseDragged
                | NSEventType::RightMouseDragged
                | NSEventType::OtherMouseDragged
        );
        let button_event = matches!(
            event_type,
            NSEventType::LeftMouseDown
                | NSEventType::LeftMouseUp
                | NSEventType::RightMouseDown
                | NSEventType::RightMouseUp
                | NSEventType::OtherMouseDown
                | NSEventType::OtherMouseUp
        );
        let buttons = Self::mouse_buttons();
        if motion || button_event || event_type == NSEventType::FlagsChanged {
            let mut sample = match position {
                Some(position) => PointerInput::sample(source, position, buttons, motion),
                None => PointerInput::buttons(source, buttons),
            };
            sample.native_token = token;
            let flags = event.modifierFlags();
            sample.modifiers = Some(KeyModifiers {
                shift: flags.contains(NSEventModifierFlags::Shift),
                ctrl: flags.contains(NSEventModifierFlags::Control),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            });
            self.0.0.send(sample);
        }
        motion
    }
}

pub(super) struct WheelHistoryScroll(pub(super) WheelInbox);

impl WheelHistoryScroll {
    pub(super) fn cancel(&self, window: Option<Entity>) {
        self.0.queue.record(NativeWheelInput {
            window,
            position: Vec2::ZERO,
            delta: Vec2::ZERO,
            phase: WheelPhase::Cancel,
            at: Clock::real().now(),
            has_native_event: false,
            precise: false,
            modifiers: KeyModifiers::default(),
        });
    }

    fn position(event: &NSEvent) -> Option<Vec2> {
        let mtm = MainThreadMarker::new()?;
        let mut window = event.window(mtm)?;
        let screen = window.convertPointToScreen(event.locationInWindow());
        for _ in 0..8 {
            let Some(parent) = window.parentWindow() else {
                break;
            };
            window = parent;
        }
        let content = window.contentView()?;
        let point = content.convertPoint_fromView(window.convertPointFromScreen(screen), None);
        let y = if content.isFlipped() {
            point.y
        } else {
            content.bounds().size.height - point.y
        };
        let scale = window.backingScaleFactor();
        let position = Vec2::new((point.x * scale) as f32, (y * scale) as f32);
        if !position.is_finite() || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(position)
    }

    fn record(&self, event: &NSEvent, window: Entity) {
        let source = event.CGEvent();
        let flags = event.modifierFlags();
        let Some(position) = Self::position(event) else {
            self.cancel(Some(window));
            return;
        };
        let phase = if event.momentumPhase() != NSEventPhase::None {
            WheelPhase::Momentum
        } else if event.phase().intersects(NSEventPhase::Cancelled) {
            WheelPhase::Cancel
        } else if event.phase().intersects(NSEventPhase::Ended) {
            WheelPhase::End
        } else if event
            .phase()
            .intersects(NSEventPhase::Began | NSEventPhase::MayBegin)
        {
            WheelPhase::Begin
        } else if event
            .phase()
            .intersects(NSEventPhase::Changed | NSEventPhase::Stationary)
        {
            WheelPhase::Changed
        } else {
            WheelPhase::Unsupported
        };
        let delta = Vec2::new(
            -event.scrollingDeltaX() as f32,
            -event.scrollingDeltaY() as f32,
        );
        self.0.queue.record(NativeWheelInput {
            window: Some(window),
            position,
            delta,
            phase,
            at: Clock::real().now(),
            has_native_event: source.is_some(),
            precise: event.hasPreciseScrollingDeltas(),
            modifiers: KeyModifiers {
                shift: flags.contains(NSEventModifierFlags::Shift),
                ctrl: flags.contains(NSEventModifierFlags::Control),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            },
        });
    }
}

pub(super) struct InputMonitor {
    pub(super) pointer: PointerMonitor,
    pub(super) wheel: WheelHistoryScroll,
    pub(super) windows: WindowInputInbox,
    pub(super) cef_wake_policy: MessageLoopWake,
    pub(super) wake: InputWake,
}

impl InputMonitor {
    pub(super) fn local(&self, event: NonNull<NSEvent>) -> *mut NSEvent {
        let native = unsafe { event.as_ref() };
        let Some((source, direct)) = self.pointer.origin(native) else {
            self.wake
                .throttle
                .request(InputWake::MOUSE_DRAG_WAKE_INTERVAL);
            return event.as_ptr();
        };
        let event_type = native.r#type();
        let scroll = event_type == NSEventType::ScrollWheel;
        let native_webview = Self::targets_webview(native);
        if !scroll || !native_webview {
            self.cef_wake_policy.begin_interaction();
        }
        let location = WindowInputInbox::physical_position(native);
        let position = location.map(|(x, y)| Vec2::new(x, y));
        let capture = direct && self.windows.suppress(source, native, position);
        let token = if direct {
            self.windows.queue(source, native)
        } else {
            0
        };
        if scroll {
            self.wheel.record(native, source);
        } else if matches!(
            event_type,
            NSEventType::Magnify
                | NSEventType::Rotate
                | NSEventType::KeyDown
                | NSEventType::FlagsChanged
        ) {
            self.wheel.cancel(Some(source));
        }
        let previous = self.pointer.0.0.position(source);
        let motion = self.pointer.record(native, source, position, token);
        self.wake.notify(
            native,
            &self.windows,
            source,
            previous,
            position,
            native_webview,
            motion,
        );
        if capture {
            return ptr::null_mut();
        }
        event.as_ptr()
    }

    fn targets_webview(event: &NSEvent) -> bool {
        let Some(marker) = MainThreadMarker::new() else {
            return false;
        };
        let Some(window) = event.window(marker) else {
            return false;
        };
        let Some(root) = window.contentView() else {
            return false;
        };
        let Some(class) = AnyClass::get(c"WKWebView") else {
            return false;
        };
        let position = match unsafe { root.superview() } {
            Some(parent) => parent.convertPoint_fromView(event.locationInWindow(), None),
            None => event.locationInWindow(),
        };
        let mut target = root.hitTest(position);
        while let Some(view) = target {
            if view.isKindOfClass(class) {
                return true;
            }
            target = unsafe { view.superview() };
        }
        false
    }
}
