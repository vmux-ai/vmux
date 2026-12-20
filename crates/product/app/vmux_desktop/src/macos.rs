use bevy::window::Window;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use bevy_cef::core::prelude::MessageLoopWakePolicy;
use objc2_app_kit::{
    NSApp, NSApplicationDidResignActiveNotification, NSEvent, NSEventMask, NSEventType, NSView,
    NSWindowDidEndLiveResizeNotification, NSWindowWillStartLiveResizeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_flex::prelude::*;
use vmux_setting::{ResolvedScheme, SystemAppearance};

use crate::driver::macos_input::{HistoryScroll, InputMonitor};
use crate::driver::window_input::WindowInputInbox;
use crate::window_interaction::WindowFrame;

pub(super) struct RuntimePlatformPlugin;

impl Plugin for RuntimePlatformPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<DeadlinePlugin<ActivationRetry>>() {
            app.add_plugins(DeadlinePlugin::<ActivationRetry>::default());
        }
        app.init_non_send::<NativeInputHandles>()
            .add_plugins(crate::window_input::WindowInputPlugin)
            .add_systems(PostStartup, seed)
            .add_message::<vmux_ecs::overlay::PopupDismissRequest>()
            .add_message::<KeyWindowRequest>()
            .add_systems(Update, activate.run_if(not(on_message::<AppExit>)))
            .add_systems(
                Update,
                (grab_key_window_on_pane_hover, key)
                    .chain()
                    .run_if(not(on_message::<AppExit>)),
            )
            .add_systems(
                Last,
                detach_native_input_handles.run_if(on_message::<AppExit>),
            )
            .add_systems(
                Startup,
                (
                    install_input_wake_monitor,
                    install_live_resize_monitor,
                    install_activation_monitor,
                    activate_primary_window,
                ),
            );
    }
}

fn seed(_non_send: bevy::ecs::system::NonSendMarker, mut system: Single<&mut SystemAppearance>) {
    crate::driver::macos_window::BackgroundWindow::configure_app();
    if system.0.is_some() {
        return;
    }
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let appearance = NSApp(mtm).effectiveAppearance().name();
    system.0 = Some(if appearance.to_string().contains("Dark") {
        ResolvedScheme::Dark
    } else {
        ResolvedScheme::Light
    });
}

#[derive(Default)]
struct NativeInputHandles {
    pointers: Option<vmux_input::PointerInbox>,
    monitors: Vec<objc2::rc::Retained<objc2::runtime::AnyObject>>,
    observers: Vec<objc2::rc::Retained<objc2::runtime::AnyObject>>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct NativeInputObservers<'w> {
    handles: NonSendMut<'w, NativeInputHandles>,
}

impl NativeInputObservers<'_> {
    fn observe(
        &mut self,
        token: objc2::rc::Retained<
            objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>,
        >,
    ) {
        let token = objc2::rc::Retained::into_raw(token) as *mut objc2::runtime::AnyObject;
        if let Some(token) = unsafe { objc2::rc::Retained::from_raw(token) } {
            self.handles.observers.push(token);
        }
    }
}

impl Drop for NativeInputHandles {
    fn drop(&mut self) {
        if let Some(pointers) = &self.pointers {
            vmux_input::PointerInboxHandle(pointers).set_native_enabled(false);
        }
        for token in &self.monitors {
            unsafe {
                NSEvent::removeMonitor(token);
            }
        }
        let center = NSNotificationCenter::defaultCenter();
        for token in &self.observers {
            unsafe {
                center.removeObserver(token);
            }
        }
    }
}

fn detach_native_input_handles(mut handles: NonSendMut<NativeInputHandles>) {
    *handles = NativeInputHandles::default();
}

fn install_activation_monitor(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut handles: NativeInputObservers,
    pointers: Res<vmux_input::PointerInbox>,
    windows: NonSend<WindowInputInbox>,
    wheel: Res<vmux_input::WheelInbox>,
) {
    let Some(proxy) = proxy else {
        return;
    };
    let proxy = (**proxy).clone();
    let pointers = pointers.clone();
    let windows = windows.clone();
    let wheel = wheel.clone();
    let block = block2::RcBlock::new(move |_notification: NonNull<NSNotification>| {
        vmux_input::PointerInboxHandle(&pointers).cancel();
        windows.deactivate();
        HistoryScroll::cancel(None, &wheel);
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    });
    let token = unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(NSApplicationDidResignActiveNotification),
            None,
            None,
            &block,
        )
    };
    handles.observe(token);
}

fn activate_primary_window(
    primary_window: Query<(Entity, &Window), With<bevy::window::PrimaryWindow>>,
) {
    let Ok((window_entity, window)) = primary_window.single() else {
        return;
    };
    if !window.visible {
        return;
    }
    if crate::driver::macos_window::BackgroundWindow::enabled() {
        crate::driver::macos_window::BackgroundWindow::order_behind_normal(window_entity);
        return;
    }
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    WINIT_WINDOWS.with_borrow(|winit_windows| {
        let Some(winit_window) = winit_windows.get_window(window_entity) else {
            return;
        };
        let Ok(handle) = winit_window.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return;
        };
        let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
        let Some(window) = view.window() else {
            return;
        };
        let app = NSApp(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        window.makeKeyAndOrderFront(None);
    });
}

fn grab_key_window_on_pane_hover(
    mut events: MessageReader<vmux_input::PointerUpdated>,
    windows: Query<&Window>,
    hierarchy: vmux_layout::window::WindowHierarchy,
    popup_windows: Query<
        Option<&bevy_cef::prelude::HostWindow>,
        (
            With<vmux_browser::PopupWebview>,
            With<vmux_ecs::KeyboardOwner>,
        ),
    >,
    panes: Query<
        (Entity, &ComputedNode),
        (
            With<vmux_layout::pane::Pane>,
            Without<vmux_layout::pane::PaneSplit>,
        ),
    >,
    mut requests: MessageWriter<KeyWindowRequest>,
) {
    if crate::driver::macos_window::BackgroundWindow::enabled() || !MacWindow::app_is_frontmost() {
        return;
    }
    for event in events.read() {
        if !event.motion || event.cancelled {
            continue;
        }
        let Some(position) = event.position_px else {
            continue;
        };
        if !windows.get(event.window).is_ok_and(|window| window.visible) {
            continue;
        }
        if popup_windows
            .iter()
            .any(|host| host.is_none_or(|host| host.0 == event.window))
        {
            continue;
        }
        if panes.iter().any(|(pane, node)| {
            hierarchy.get(pane) == Some(event.window)
                && vmux_flex::ComputedNodeOps(node).contains(position)
        }) {
            requests.write(KeyWindowRequest(event.window));
        }
    }
}

#[derive(Message)]
struct KeyWindowRequest(Entity);

fn key(mut requests: MessageReader<KeyWindowRequest>) {
    for request in requests.read() {
        MacWindow::ensure_key(request.0);
    }
}

pub(crate) struct MacWindow;

impl MacWindow {
    fn app_is_frontmost() -> bool {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return false;
        };
        NSApp(mtm).isActive()
    }

    pub(crate) fn ensure_key(window_entity: Entity) -> bool {
        if crate::driver::macos_window::BackgroundWindow::enabled() {
            return crate::driver::macos_window::BackgroundWindow::order_behind_normal(
                window_entity,
            );
        }
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return false;
        };
        WINIT_WINDOWS.with_borrow(|winit_windows| {
            let Some(winit_window) = winit_windows.get_window(window_entity) else {
                return false;
            };
            let Ok(handle) = winit_window.window_handle() else {
                return false;
            };
            let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
                return false;
            };
            let view: &NSView = unsafe { &*appkit.ns_view.as_ptr().cast::<NSView>() };
            let Some(window) = view.window() else {
                return false;
            };
            let app = NSApp(mtm);
            if app.isActive() && window.isKeyWindow() {
                return true;
            }
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            window.makeKeyAndOrderFront(None);
            false
        })
    }
}

struct ActivationRetry;

#[derive(Component, Default)]
pub(super) struct Activation {
    started_at: Option<Instant>,
    confirmed: bool,
}

fn activate(
    mut activations: Query<
        (Entity, &mut Activation),
        (
            With<crate::boot_status::SplashStatus>,
            Without<Deadline<ActivationRetry>>,
        ),
    >,
    clock: Option<Res<Clock>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    if crate::driver::macos_window::BackgroundWindow::enabled() {
        for (_, mut activation) in &mut activations {
            activation.confirmed = true;
        }
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| vmux_ecs::time::ClockOps(clock).now());
    for (entity, mut activation) in &mut activations {
        if activation.confirmed {
            continue;
        }
        let started = *activation.started_at.get_or_insert(now);
        let frontmost = if MacWindow::app_is_frontmost() {
            true
        } else {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                #[allow(deprecated)]
                NSApp(mtm).activateIgnoringOtherApps(true);
            }
            false
        };
        if frontmost || now.saturating_duration_since(started) >= Duration::from_secs(10) {
            activation.confirmed = true;
        } else if let Some(clock) = clock.as_deref() {
            commands
                .entity(entity)
                .insert(Deadline::<ActivationRetry>::after(
                    clock,
                    Duration::from_millis(50),
                ));
        } else if let Some(proxy) = &proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }
}

impl From<NSRect> for WindowFrame {
    fn from(rect: NSRect) -> Self {
        Self {
            x: rect.origin.x,
            y: rect.origin.y,
            width: rect.size.width,
            height: rect.size.height,
        }
    }
}

impl WindowFrame {
    pub(super) fn to_ns_rect(self) -> NSRect {
        NSRect::new(
            NSPoint::new(self.x, self.y),
            NSSize::new(self.width, self.height),
        )
    }
}

fn install_input_wake_monitor(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    runtime: Option<Res<vmux_ecs::TokioRuntime>>,
    cef_wake_policy: Res<MessageLoopWakePolicy>,
    pointer_inbox: Res<vmux_input::PointerInbox>,
    wheel_inbox: Res<vmux_input::WheelInbox>,
    window_inputs: NonSend<WindowInputInbox>,
    mut handles: NonSendMut<NativeInputHandles>,
) {
    if crate::driver::macos_window::BackgroundWindow::enabled() {
        return;
    }
    let Some(proxy) = proxy else {
        return;
    };
    let proxy = (**proxy).clone();
    let runtime = runtime.map(|rt| rt.clone()).unwrap_or_default();
    let wake = InputMonitor::wake_throttle(&runtime, move || {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    });
    let local = InputMonitor {
        pointer: pointer_inbox.clone(),
        wheel: wheel_inbox.clone(),
        windows: window_inputs.clone(),
        cef_wake_policy: cef_wake_policy.clone(),
        wake: wake.clone(),
    };
    let local_block =
        block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent { local.local(event) });
    let global_pointer = pointer_inbox.clone();
    let global_window_inputs = window_inputs.clone();
    let global_wake = wake.clone();
    let global_block = block2::RcBlock::new(move |event: NonNull<NSEvent>| {
        let event_type = unsafe { event.as_ref() }.r#type();
        if event_type == NSEventType::LeftMouseUp {
            global_window_inputs.cancel_captured();
        }
        vmux_input::PointerInboxHandle(&global_pointer)
            .release_outside(InputMonitor::mouse_buttons());
        global_wake(InputMonitor::MOUSE_MOVE_WAKE_INTERVAL);
    });
    let mouse_mask = NSEventMask::MouseMoved
        | NSEventMask::LeftMouseDown
        | NSEventMask::LeftMouseUp
        | NSEventMask::LeftMouseDragged
        | NSEventMask::RightMouseDown
        | NSEventMask::RightMouseUp
        | NSEventMask::RightMouseDragged
        | NSEventMask::OtherMouseDown
        | NSEventMask::OtherMouseUp
        | NSEventMask::OtherMouseDragged;
    let local_mask = mouse_mask
        | NSEventMask::ScrollWheel
        | NSEventMask::Magnify
        | NSEventMask::Rotate
        | NSEventMask::KeyDown
        | NSEventMask::KeyUp
        | NSEventMask::FlagsChanged;
    let global_mask = NSEventMask::LeftMouseDown
        | NSEventMask::LeftMouseUp
        | NSEventMask::RightMouseDown
        | NSEventMask::RightMouseUp
        | NSEventMask::OtherMouseDown
        | NSEventMask::OtherMouseUp;
    let local_token =
        unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(local_mask, &local_block) };
    let global_token =
        NSEvent::addGlobalMonitorForEventsMatchingMask_handler(global_mask, &global_block);
    if let Some(token) = local_token {
        vmux_input::PointerInboxHandle(&pointer_inbox).set_native_enabled(true);
        handles.pointers = Some(pointer_inbox.clone());
        handles.monitors.push(token);
    }
    if let Some(token) = global_token {
        handles.pointers = Some(pointer_inbox.clone());
        handles.monitors.push(token);
    }
}

fn install_live_resize_monitor(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    pointers: Res<vmux_input::PointerInbox>,
    window_inputs: NonSend<WindowInputInbox>,
    mut handles: NativeInputObservers,
) {
    let Some(proxy) = proxy else {
        return;
    };
    let (start_name, end_name) = unsafe {
        (
            NSWindowWillStartLiveResizeNotification,
            NSWindowDidEndLiveResizeNotification,
        )
    };
    let center = NSNotificationCenter::defaultCenter();
    let start_proxy = (**proxy).clone();
    let start_pointers = pointers.clone();
    let start_inputs = window_inputs.clone();
    let start_block = block2::RcBlock::new(move |notification: NonNull<NSNotification>| {
        if let Some(object) = unsafe { notification.as_ref() }.object()
            && let Some(window) = vmux_input::PointerInboxHandle(&start_pointers)
                .source((&*object as *const objc2::runtime::AnyObject) as isize)
        {
            start_inputs.queue_resize(window, true);
        }
        let _ = start_proxy.send_event(WinitUserEvent::WakeUp);
    });
    let end_proxy = (**proxy).clone();
    let end_pointers = pointers.clone();
    let end_inputs = window_inputs.clone();
    let end_block = block2::RcBlock::new(move |notification: NonNull<NSNotification>| {
        if let Some(object) = unsafe { notification.as_ref() }.object()
            && let Some(window) = vmux_input::PointerInboxHandle(&end_pointers)
                .source((&*object as *const objc2::runtime::AnyObject) as isize)
        {
            end_inputs.queue_resize(window, false);
        }
        let _ = end_proxy.send_event(WinitUserEvent::WakeUp);
    });
    let start_token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(start_name),
            None,
            None,
            &start_block,
        )
    };
    let end_token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(end_name), None, None, &end_block)
    };
    handles.observe(start_token);
    handles.observe(end_token);
}
