use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy_cef::core::prelude::MessageLoopWakePolicy;
use objc2::runtime::{AnyClass, NSObjectProtocol};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventPhase, NSEventType};
use vmux_api::input::KeyModifiers;

use crate::driver::window_input::WindowInputInbox;
use crate::window_interaction::WindowResizeDragControl;

pub(crate) struct InputMonitor {
    pub(crate) pointer: vmux_input::PointerInbox,
    pub(crate) wheel: vmux_input::WheelInbox,
    pub(crate) windows: WindowInputInbox,
    pub(crate) cef_wake_policy: MessageLoopWakePolicy,
    pub(crate) wake: Arc<dyn Fn(Duration) + Send + Sync>,
}

impl InputMonitor {
    pub(crate) const MOUSE_MOVE_WAKE_INTERVAL: Duration = Duration::from_millis(33);
    const MOUSE_DRAG_WAKE_INTERVAL: Duration = Duration::from_millis(16);

    pub(crate) fn wake_throttle(
        runtime: &vmux_ecs::TokioRuntime,
        callback: impl Fn() + Send + 'static,
    ) -> Arc<dyn Fn(Duration) + Send + Sync> {
        let pending_interval_ns = Arc::new(AtomicU64::new(u64::MAX));
        let task_pending_interval_ns = Arc::clone(&pending_interval_ns);
        let notify = Arc::new(tokio::sync::Notify::new());
        let task_notify = Arc::clone(&notify);
        vmux_ecs::TokioRuntimeOps(runtime)
            .handle()
            .spawn(async move {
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
                            let elapsed = Instant::now().saturating_duration_since(last);
                            if elapsed < interval
                                && tokio::time::timeout(interval - elapsed, task_notify.notified())
                                    .await
                                    .is_ok()
                            {
                                interval_ns = interval_ns
                                    .min(task_pending_interval_ns.swap(u64::MAX, Ordering::AcqRel));
                                continue;
                            }
                        }
                        callback();
                        last_fire = Some(Instant::now());
                        interval_ns = task_pending_interval_ns.swap(u64::MAX, Ordering::AcqRel);
                        if interval_ns == u64::MAX {
                            break;
                        }
                    }
                }
            });
        Arc::new(move |min_interval: Duration| {
            let min_interval = min_interval.as_nanos().min(u64::MAX as u128) as u64;
            pending_interval_ns.fetch_min(min_interval, Ordering::Relaxed);
            notify.notify_one();
        })
    }

    fn event_window_is_key(event: &NSEvent) -> bool {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return false;
        };
        event.window(mtm).is_some_and(|window| window.isKeyWindow())
    }

    pub(crate) fn mouse_buttons() -> bevy_cef::core::prelude::NativeMouseButtons {
        let pressed = NSEvent::pressedMouseButtons();
        bevy_cef::core::prelude::NativeMouseButtons {
            left: pressed & 1 != 0,
            right: pressed & (1 << 1) != 0,
            middle: pressed & (1 << 2) != 0,
        }
    }

    pub(crate) fn local(&self, event: NonNull<NSEvent>) -> *mut NSEvent {
        let input = WindowInput(unsafe { event.as_ref() });
        let Some((source, direct)) = input.origin(&self.pointer) else {
            (self.wake)(Self::MOUSE_DRAG_WAKE_INTERVAL);
            return event.as_ptr();
        };
        let event_type = input.0.r#type();
        let scroll = event_type == NSEventType::ScrollWheel;
        let native_webview = input.targets_webview();
        if !scroll || !native_webview {
            self.cef_wake_policy.begin_interaction();
        }
        let location = WindowInputInbox::physical_position(input.0);
        let position = location.map(|(x, y)| Vec2::new(x, y));
        let capture = direct && self.windows.suppress(source, input.0, position);
        let token = if direct {
            self.windows.queue(source, input.0)
        } else {
            0
        };
        if scroll {
            HistoryScroll::record(input.0, source, &self.wheel);
        } else if matches!(
            event_type,
            NSEventType::Magnify
                | NSEventType::Rotate
                | NSEventType::KeyDown
                | NSEventType::FlagsChanged
        ) {
            HistoryScroll::cancel(Some(source), &self.wheel);
        }
        let previous = vmux_input::PointerInboxHandle(&self.pointer).position(source);
        let motion = self.pointer(&input, source, position, token);
        self.wake(&input, source, previous, position, native_webview, motion);
        if capture {
            return std::ptr::null_mut();
        }
        event.as_ptr()
    }

    fn pointer(
        &self,
        input: &WindowInput<'_>,
        source: Entity,
        position: Option<Vec2>,
        token: u64,
    ) -> bool {
        let event_type = input.0.r#type();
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
                Some(position) => {
                    vmux_input::PointerInput::sample(source, position, buttons, motion)
                }
                None => vmux_input::PointerInput::buttons(source, buttons),
            };
            sample.native_token = token;
            let flags = input.0.modifierFlags();
            sample.modifiers = Some(KeyModifiers {
                shift: flags.contains(NSEventModifierFlags::Shift),
                ctrl: flags.contains(NSEventModifierFlags::Control),
                alt: flags.contains(NSEventModifierFlags::Option),
                super_key: flags.contains(NSEventModifierFlags::Command),
            });
            vmux_input::PointerInboxHandle(&self.pointer).send(sample);
        }
        motion
    }

    fn wake(
        &self,
        input: &WindowInput<'_>,
        source: Entity,
        previous: Option<Vec2>,
        position: Option<Vec2>,
        native_webview: bool,
        motion: bool,
    ) {
        let event_type = input.0.r#type();
        let page_changed = match (previous, position) {
            (Some(previous), Some(position)) => {
                vmux_browser::NativeBridge::windowed_page_changed(previous, position)
            }
            _ => false,
        };
        let scale = objc2::MainThreadMarker::new()
            .and_then(|marker| input.0.window(marker))
            .map_or(1.0, |window| window.backingScaleFactor() as f32);
        let near_edge = position.is_some_and(|position| {
            vmux_browser::NativeBridge::windowed_page_edge_contains(
                position,
                vmux_layout::pane::ResizeGripOps::minimum_width(scale) * 0.5,
            )
        });
        let over_grip = position.is_some_and(|position| self.windows.grip_inside(source, position));
        let sampled = position.is_some_and(|position| {
            vmux_browser::NativeBridge::windowed_page_contains_point(position.x, position.y)
        });
        if motion {
            let interval = if event_type == NSEventType::MouseMoved {
                Self::MOUSE_MOVE_WAKE_INTERVAL
            } else {
                Self::MOUSE_DRAG_WAKE_INTERVAL
            };
            if WindowResizeDragControl::motion_should_wake(
                event_type != NSEventType::MouseMoved,
                sampled,
                self.windows.was_windowed(source),
                Self::event_window_is_key(input.0),
                page_changed,
            ) || near_edge
                || over_grip
            {
                (self.wake)(interval);
            }
        } else if event_type == NSEventType::ScrollWheel {
            if WindowResizeDragControl::scroll_should_wake(
                self.windows.layout_inside(source),
                sampled,
                native_webview,
            ) {
                (self.wake)(Self::MOUSE_DRAG_WAKE_INTERVAL);
            }
        } else {
            (self.wake)(Self::MOUSE_DRAG_WAKE_INTERVAL);
        }
    }
}

struct WindowInput<'a>(&'a NSEvent);

impl WindowInput<'_> {
    fn origin(&self, pointer: &vmux_input::PointerInbox) -> Option<(Entity, bool)> {
        let pointer = vmux_input::PointerInboxHandle(pointer);
        let native_window = objc2::MainThreadMarker::new().and_then(|mtm| self.0.window(mtm));
        let direct = native_window.as_ref().and_then(|window| {
            pointer.source((&**window as *const objc2_app_kit::NSWindow) as isize)
        });
        let mut source = direct;
        let mut parent = native_window;
        for _ in 0..8 {
            if source.is_some() {
                break;
            }
            let window = parent?;
            parent = window.parentWindow();
            source = parent.as_ref().and_then(|window| {
                pointer.source((&**window as *const objc2_app_kit::NSWindow) as isize)
            });
        }
        source.map(|source| (source, direct.is_some()))
    }

    fn targets_webview(&self) -> bool {
        let Some(marker) = objc2::MainThreadMarker::new() else {
            return false;
        };
        let Some(window) = self.0.window(marker) else {
            return false;
        };
        let Some(root) = window.contentView() else {
            return false;
        };
        let Some(class) = AnyClass::get(c"WKWebView") else {
            return false;
        };
        let position = match unsafe { root.superview() } {
            Some(parent) => parent.convertPoint_fromView(self.0.locationInWindow(), None),
            None => self.0.locationInWindow(),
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

pub(crate) struct HistoryScroll;

impl HistoryScroll {
    fn record(event: &NSEvent, window: Entity, inbox: &vmux_input::WheelInbox) {
        let source = event.CGEvent();
        let flags = event.modifierFlags();
        let Some(position) = Self::position(event) else {
            Self::cancel(Some(window), inbox);
            return;
        };
        let phase = if event.momentumPhase() != NSEventPhase::None {
            vmux_input::WheelPhase::Momentum
        } else if event.phase().intersects(NSEventPhase::Cancelled) {
            vmux_input::WheelPhase::Cancel
        } else if event.phase().intersects(NSEventPhase::Ended) {
            vmux_input::WheelPhase::End
        } else if event
            .phase()
            .intersects(NSEventPhase::Began | NSEventPhase::MayBegin)
        {
            vmux_input::WheelPhase::Begin
        } else if event
            .phase()
            .intersects(NSEventPhase::Changed | NSEventPhase::Stationary)
        {
            vmux_input::WheelPhase::Changed
        } else {
            vmux_input::WheelPhase::Unsupported
        };
        let delta = Vec2::new(
            -event.scrollingDeltaX() as f32,
            -event.scrollingDeltaY() as f32,
        );
        vmux_input::WheelInboxHandle(inbox).record(vmux_input::NativeWheelInput {
            window: Some(window),
            position,
            delta,
            phase,
            at: Instant::now(),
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

    fn position(event: &NSEvent) -> Option<Vec2> {
        let mtm = objc2::MainThreadMarker::new()?;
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

    pub(crate) fn cancel(window: Option<Entity>, inbox: &vmux_input::WheelInbox) {
        vmux_input::WheelInboxHandle(inbox).record(vmux_input::NativeWheelInput {
            window,
            position: Vec2::ZERO,
            delta: Vec2::ZERO,
            phase: vmux_input::WheelPhase::Cancel,
            at: Instant::now(),
            has_native_event: false,
            precise: false,
            modifiers: KeyModifiers::default(),
        });
    }
}
