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
use vmux_flex::{NodeRect, NodeRectPoint};
use vmux_input::{
    NativeWheelInput, PointerButtons, PointerInbox, PointerInput, PointerMailboxUpdate,
    PointerPosition, PointerWindow, WheelInbox, WheelPhase, WheelQueued,
};
use vmux_shell::pane::RESIZE_GRIP_MINIMUM_WIDTH;

use super::window_input::{PhysicalPosition, QueuedToken, SuppressedInput, WindowInputInbox};
use super::window_interaction::InputShouldWake;

#[derive(Clone)]
pub(super) struct WakeThrottle {
    pending_interval_ns: Arc<AtomicU64>,
    notify: Arc<Notify>,
}

impl<F: Fn() + Send + 'static> From<(&vmux_ecs::AsyncRuntime, F)> for WakeThrottle {
    fn from((runtime, callback): (&vmux_ecs::AsyncRuntime, F)) -> Self {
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
                        let elapsed =
                            Instant::from(&Clock::default()).saturating_duration_since(last);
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
                    last_fire = Some(Instant::from(&Clock::default()));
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
}

#[derive(Clone, Copy)]
pub(super) struct WakeRequest;

impl From<(&WakeThrottle, Duration)> for WakeRequest {
    fn from((throttle, min_interval): (&WakeThrottle, Duration)) -> Self {
        let min_interval = min_interval.as_nanos().min(u64::MAX as u128) as u64;
        throttle
            .pending_interval_ns
            .fetch_min(min_interval, Ordering::Relaxed);
        throttle.notify.notify_one();
        Self
    }
}

pub(super) struct InputWake {
    pub(super) windowed_frames: WindowedPageFrames,
    pub(super) throttle: WakeThrottle,
}

impl InputWake {
    pub(super) const MOUSE_MOVE_WAKE_INTERVAL: Duration = Duration::from_millis(33);
    const MOUSE_DRAG_WAKE_INTERVAL: Duration = Duration::from_millis(16);
}

#[derive(Clone, Copy)]
struct InputWakeNotified;

impl
    From<(
        &InputWake,
        &NSEvent,
        &WindowInputInbox,
        Entity,
        Option<Vec2>,
        Option<Vec2>,
        bool,
        bool,
    )> for InputWakeNotified
{
    fn from(
        (wake, event, windows, source, previous, position, native_webview, motion): (
            &InputWake,
            &NSEvent,
            &WindowInputInbox,
            Entity,
            Option<Vec2>,
            Option<Vec2>,
            bool,
            bool,
        ),
    ) -> Self {
        let event_type = event.r#type();
        let page_changed = match (previous, position) {
            (Some(previous), Some(position)) => bool::from(WindowedPageChanged {
                mailbox: &wake.windowed_frames.0,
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
                mailbox: &wake.windowed_frames.0,
                point: position,
                margin: RESIZE_GRIP_MINIMUM_WIDTH * scale * 0.5,
            })
        });
        let over_grip = position.is_some_and(|position| {
            windows.borrow().pane_grips.iter().any(|(owner, grip)| {
                *owner == source && bool::from(NodeRectPoint(NodeRect::from(grip), position))
            })
        });
        let sampled = position.is_some_and(|position| {
            bool::from(WindowedPagePointQuery(
                &wake.windowed_frames.0,
                position.x,
                position.y,
            ))
        });
        if motion {
            let interval = if event_type == NSEventType::MouseMoved {
                InputWake::MOUSE_MOVE_WAKE_INTERVAL
            } else {
                InputWake::MOUSE_DRAG_WAKE_INTERVAL
            };
            let key_window = MainThreadMarker::new()
                .and_then(|mtm| event.window(mtm))
                .is_some_and(|window| window.isKeyWindow());
            let was_windowed = windows.borrow().windowed.contains(&source);
            if InputShouldWake::from((
                event_type != NSEventType::MouseMoved,
                sampled,
                was_windowed,
                key_window,
                page_changed,
            ))
            .0 || near_edge
                || over_grip
            {
                let _ = WakeRequest::from((&wake.throttle, interval));
            }
        } else if event_type == NSEventType::ScrollWheel {
            let layout_inside = windows.borrow().layout.contains(&source);
            if InputShouldWake::from((layout_inside, sampled, native_webview)).0 {
                let _ = WakeRequest::from((&wake.throttle, InputWake::MOUSE_DRAG_WAKE_INTERVAL));
            }
        } else {
            let _ = WakeRequest::from((&wake.throttle, InputWake::MOUSE_DRAG_WAKE_INTERVAL));
        }
        Self
    }
}

pub(super) struct PointerMonitor(pub(super) PointerInbox);

struct PointerOrigin(Option<(Entity, bool)>);

impl From<(&PointerMonitor, &NSEvent)> for PointerOrigin {
    fn from((monitor, event): (&PointerMonitor, &NSEvent)) -> Self {
        let native_window = MainThreadMarker::new().and_then(|mtm| event.window(mtm));
        let direct = native_window.as_ref().and_then(|window| {
            PointerWindow::from((&monitor.0.0, (&**window as *const NSWindow) as isize)).0
        });
        let mut source = direct;
        let mut parent = native_window;
        for _ in 0..8 {
            if source.is_some() {
                break;
            }
            let Some(window) = parent else {
                return Self(None);
            };
            parent = window.parentWindow();
            source = parent.as_ref().and_then(|window| {
                PointerWindow::from((&monitor.0.0, (&**window as *const NSWindow) as isize)).0
            });
        }
        Self(source.map(|source| (source, direct.is_some())))
    }
}

struct PointerMotion(bool);

impl From<(&PointerMonitor, &NSEvent, Entity, Option<Vec2>, u64)> for PointerMotion {
    fn from(
        (monitor, event, source, position, token): (
            &PointerMonitor,
            &NSEvent,
            Entity,
            Option<Vec2>,
            u64,
        ),
    ) -> Self {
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
        let pressed = NSEvent::pressedMouseButtons();
        let buttons = PointerButtons {
            left: pressed & 1 != 0,
            right: pressed & (1 << 1) != 0,
            middle: pressed & (1 << 2) != 0,
        };
        if motion || button_event || event_type == NSEventType::FlagsChanged {
            let mut sample = match position {
                Some(position) => PointerInput::from((source, position, buttons, motion)),
                None => PointerInput::from((source, buttons)),
            };
            sample.native_token = token;
            let flags = event.modifierFlags();
            sample.modifiers = Some(KeyModifiers {
                shift: flags.contains(NSEventModifierFlags::Shift),
                ctrl: flags.contains(NSEventModifierFlags::Control),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            });
            let _ = PointerMailboxUpdate::from((&monitor.0.0, sample));
        }
        Self(motion)
    }
}

pub(super) struct WheelHistoryScroll(pub(super) WheelInbox);

#[derive(Clone, Copy)]
pub(super) struct WheelRecorded;

impl From<(&WheelHistoryScroll, Option<Entity>)> for WheelRecorded {
    fn from((wheel, window): (&WheelHistoryScroll, Option<Entity>)) -> Self {
        let _ = WheelQueued::from((
            &wheel.0.queue,
            NativeWheelInput {
                window,
                position: Vec2::ZERO,
                delta: Vec2::ZERO,
                phase: WheelPhase::Cancel,
                at: Instant::from(&Clock::default()),
                has_native_event: false,
                precise: false,
                modifiers: KeyModifiers::default(),
            },
        ));
        Self
    }
}

impl From<(&WheelHistoryScroll, &NSEvent, Entity)> for WheelRecorded {
    fn from((wheel, event, window): (&WheelHistoryScroll, &NSEvent, Entity)) -> Self {
        let source = event.CGEvent();
        let flags = event.modifierFlags();
        let position = (|| -> Option<Vec2> {
            let mtm = MainThreadMarker::new()?;
            let mut ns_window = event.window(mtm)?;
            let screen = ns_window.convertPointToScreen(event.locationInWindow());
            for _ in 0..8 {
                let Some(parent) = ns_window.parentWindow() else {
                    break;
                };
                ns_window = parent;
            }
            let content = ns_window.contentView()?;
            let point =
                content.convertPoint_fromView(ns_window.convertPointFromScreen(screen), None);
            let y = if content.isFlipped() {
                point.y
            } else {
                content.bounds().size.height - point.y
            };
            let scale = ns_window.backingScaleFactor();
            let pos = Vec2::new((point.x * scale) as f32, (y * scale) as f32);
            if !pos.is_finite() || !scale.is_finite() || scale <= 0.0 {
                return None;
            }
            Some(pos)
        })();
        let Some(position) = position else {
            return Self::from((wheel, Some(window)));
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
        let _ = WheelQueued::from((
            &wheel.0.queue,
            NativeWheelInput {
                window: Some(window),
                position,
                delta,
                phase,
                at: Instant::from(&Clock::default()),
                has_native_event: source.is_some(),
                precise: event.hasPreciseScrollingDeltas(),
                modifiers: KeyModifiers {
                    shift: flags.contains(NSEventModifierFlags::Shift),
                    ctrl: flags.contains(NSEventModifierFlags::Control),
                    alt: flags.contains(NSEventModifierFlags::Option),
                    super_key: flags.contains(NSEventModifierFlags::Command),
                },
            },
        ));
        Self
    }
}

pub(super) struct InputMonitor {
    pub(super) pointer: PointerMonitor,
    pub(super) wheel: WheelHistoryScroll,
    pub(super) windows: WindowInputInbox,
    pub(super) cef_wake_policy: MessageLoopWake,
    pub(super) wake: InputWake,
}

pub(super) struct HandledNativeEvent(pub(super) *mut NSEvent);

impl From<(&InputMonitor, NonNull<NSEvent>)> for HandledNativeEvent {
    fn from((monitor, event): (&InputMonitor, NonNull<NSEvent>)) -> Self {
        let native = unsafe { event.as_ref() };
        let Some((source, direct)) = PointerOrigin::from((&monitor.pointer, native)).0 else {
            let _ =
                WakeRequest::from((&monitor.wake.throttle, InputWake::MOUSE_DRAG_WAKE_INTERVAL));
            return Self(event.as_ptr());
        };
        let event_type = native.r#type();
        let scroll = event_type == NSEventType::ScrollWheel;
        let native_webview = (|| -> bool {
            let Some(marker) = MainThreadMarker::new() else {
                return false;
            };
            let Some(window) = native.window(marker) else {
                return false;
            };
            let Some(root) = window.contentView() else {
                return false;
            };
            let Some(class) = AnyClass::get(c"WKWebView") else {
                return false;
            };
            let position = match unsafe { root.superview() } {
                Some(parent) => parent.convertPoint_fromView(native.locationInWindow(), None),
                None => native.locationInWindow(),
            };
            let mut target = root.hitTest(position);
            while let Some(view) = target {
                if view.isKindOfClass(class) {
                    return true;
                }
                target = unsafe { view.superview() };
            }
            false
        })();
        if !scroll || !native_webview {
            let () = (&monitor.cef_wake_policy).into();
        }
        let location = PhysicalPosition::from(native).0;
        let position = location.map(|(x, y)| Vec2::new(x, y));
        let capture =
            direct && SuppressedInput::from((&monitor.windows, source, native, position)).0;
        let token = if direct {
            QueuedToken::from((&monitor.windows, source, native)).0
        } else {
            0
        };
        if scroll {
            let _ = WheelRecorded::from((&monitor.wheel, native, source));
        } else if matches!(
            event_type,
            NSEventType::Magnify
                | NSEventType::Rotate
                | NSEventType::KeyDown
                | NSEventType::FlagsChanged
        ) {
            let _ = WheelRecorded::from((&monitor.wheel, Some(source)));
        }
        let previous = PointerPosition::from((&monitor.pointer.0.0, source)).0;
        let motion = PointerMotion::from((&monitor.pointer, native, source, position, token)).0;
        let _ = InputWakeNotified::from((
            &monitor.wake,
            native,
            &monitor.windows,
            source,
            previous,
            position,
            native_webview,
            motion,
        ));
        if capture {
            return Self(ptr::null_mut());
        }
        Self(event.as_ptr())
    }
}
