use std::env;
use std::ptr::NonNull;
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::NonSendMarker;
use bevy_window::PrimaryWindow;
use bevy_window::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_app_kit::{
    NSApp, NSApplicationActivationPolicy, NSApplicationDidResignActiveNotification, NSEvent,
    NSEventMask, NSEventType, NSView, NSWindowDidEndLiveResizeNotification,
    NSWindowWillStartLiveResizeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_cef::core::prelude::MessageLoopWake;
use vmux_cef::prelude::HostWindow;
use vmux_contract::overlay::PopupDismissRequest;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_flex::prelude::*;
use vmux_input::{
    PointerButtons, PointerInbox, PointerMailboxUpdate, PointerUpdated, PointerWindow, WheelInbox,
};
use vmux_setting::{ResolvedScheme, SystemAppearance};
use vmux_shell::pane::{Pane, PaneSplit};
use vmux_shell::window::WindowHierarchy;

use crate::boot_status::SplashStatus;
use crate::platform::{
    AfterPanicHook, BeforePanicHook, DesktopEnvConfig, ProcessDesktopEnv, WindowAppId,
    WindowFocused,
};

pub use desktop::DesktopPlatformPlugin;
use input::{
    HandledNativeEvent, InputMonitor, InputWake, PointerMonitor, WakeRequest, WakeThrottle,
    WheelHistoryScroll, WheelRecorded,
};
#[cfg(test)]
pub(crate) use menu::EditMenuEnabled;
pub(crate) use menu::MacosMenuPlugin;
pub(crate) use surface::MacosSurfacePlugin;
pub(crate) use url::MacosDeepLinkPlugin;
use window::MacWindow;
use window_input::{WindowInboxReset, WindowInputInbox, WindowInputPlugin};

mod desktop;
#[cfg(feature = "native-glass")]
mod glass;
mod input;
mod menu;
#[cfg(feature = "native-glass")]
mod splash;
mod surface;
mod url;
mod window;
mod window_input;
mod window_interaction;

pub(crate) const MIN_FOREGROUND_CEF_WAKE_INTERVAL: Duration = Duration::from_millis(250);
pub(crate) const STARTS_HIDDEN_FOR_NATIVE_GLASS: bool = cfg!(feature = "native-glass");

impl From<()> for BeforePanicHook {
    fn from((): ()) -> Self {
        let _ = vmux_simulator::CoreSimulatorKeyboardHelper::from(());
        Self
    }
}

impl From<()> for AfterPanicHook {
    fn from((): ()) -> Self {
        Self
    }
}

impl From<()> for DesktopEnvConfig {
    fn from((): ()) -> Self {
        Self::from(ProcessDesktopEnv(env::vars().collect()))
    }
}

impl From<WindowAppId> for Option<String> {
    fn from(_: WindowAppId) -> Self {
        None
    }
}

pub(crate) struct MacosRuntimePlugin;

impl Plugin for MacosRuntimePlugin {
    fn build(&self, app: &mut App) {
        app.init_non_send::<NativeInputHandles>()
            .add_plugins((
                DeadlinePlugin::<ActivationRetry>::default(),
                WindowInputPlugin,
            ))
            .add_observer(attach_activation)
            .add_systems(PostStartup, seed)
            .add_message::<PopupDismissRequest>()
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

fn attach_activation(trigger: On<Add<SplashStatus>>, mut commands: Commands) {
    commands
        .entity(trigger.entity)
        .insert(Activation::default());
}

fn seed(_non_send: NonSendMarker, mut system: Single<&mut SystemAppearance>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    if DesktopEnvConfig::from(()).background {
        NSApp(mtm).setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    }
    if system.0.is_some() {
        return;
    }
    let appearance = NSApp(mtm).effectiveAppearance().name();
    system.0 = Some(if appearance.to_string().contains("Dark") {
        ResolvedScheme::Dark
    } else {
        ResolvedScheme::Light
    });
}

#[derive(Default)]
struct NativeInputHandles {
    pointers: Option<PointerInbox>,
    monitors: Vec<Retained<AnyObject>>,
    observers: Vec<Retained<AnyObject>>,
}

struct NotificationToken(Retained<AnyObject>);

impl TryFrom<Retained<ProtocolObject<dyn NSObjectProtocol>>> for NotificationToken {
    type Error = ();

    fn try_from(
        token: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    ) -> Result<Self, Self::Error> {
        let raw = Retained::into_raw(token) as *mut AnyObject;
        unsafe { Retained::from_raw(raw) }.map(Self).ok_or(())
    }
}

impl Drop for NativeInputHandles {
    fn drop(&mut self) {
        if let Some(pointers) = &self.pointers {
            let _ = PointerMailboxUpdate::from((&pointers.0, false));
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
    mut handles: NonSendMut<NativeInputHandles>,
    pointers: Query<&PointerInbox>,
    windows: NonSend<WindowInputInbox>,
    wheels: Query<&WheelInbox>,
) {
    let (Some(proxy), Ok(pointers), Ok(wheel)) = (proxy, pointers.single(), wheels.single()) else {
        return;
    };
    let proxy = (**proxy).clone();
    let pointers = pointers.clone();
    let windows = windows.clone();
    let wheel = WheelHistoryScroll(wheel.clone());
    let block = block2::RcBlock::new(move |_notification: NonNull<NSNotification>| {
        let () = (&pointers.0).into();
        let _ = WindowInboxReset::from((&windows, true));
        let _ = WheelRecorded::from((&wheel, None));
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
    if let Ok(token) = NotificationToken::try_from(token) {
        handles.observers.push(token.0);
    }
}

fn activate_primary_window(primary_window: Query<(Entity, &Window), With<PrimaryWindow>>) {
    let Ok((window_entity, window)) = primary_window.single() else {
        return;
    };
    if !window.visible {
        return;
    }
    if DesktopEnvConfig::from(()).background {
        let _ = bool::from(MacWindow(window_entity));
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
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
    env: Option<Res<DesktopEnvConfig>>,
    mut events: MessageReader<PointerUpdated>,
    windows: Query<&Window>,
    hierarchy: WindowHierarchy,
    popup_windows: Query<
        Option<&HostWindow>,
        (
            With<vmux_browser::PopupWebview>,
            With<vmux_ecs::KeyboardOwner>,
        ),
    >,
    panes: Query<(Entity, &ComputedNode), (With<Pane>, Without<PaneSplit>)>,
    mut requests: MessageWriter<KeyWindowRequest>,
) {
    if env.as_deref().map_or_else(
        || DesktopEnvConfig::from(()).background,
        |env| env.background,
    ) || !MainThreadMarker::new().is_some_and(|mtm| NSApp(mtm).isActive())
    {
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
                && bool::from(NodeRectPoint(NodeRect::from(node), position))
        }) {
            requests.write(KeyWindowRequest(event.window));
        }
    }
}

#[derive(Message)]
struct KeyWindowRequest(Entity);

fn key(mut requests: MessageReader<KeyWindowRequest>) {
    for request in requests.read() {
        let _ = WindowFocused::from(request.0);
    }
}

struct ActivationRetry;

#[derive(Component, Default)]
struct Activation {
    started_at: Option<Instant>,
    confirmed: bool,
}

fn activate(
    env: Option<Res<DesktopEnvConfig>>,
    mut activations: Query<
        (Entity, &mut Activation),
        (With<SplashStatus>, Without<Deadline<ActivationRetry>>),
    >,
    clock: Option<Res<Clock>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    if env.as_deref().map_or_else(
        || DesktopEnvConfig::from(()).background,
        |env| env.background,
    ) {
        for (_, mut activation) in &mut activations {
            activation.confirmed = true;
        }
        return;
    }
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut activation) in &mut activations {
        if activation.confirmed {
            continue;
        }
        let started = *activation.started_at.get_or_insert(now);
        let frontmost = if MainThreadMarker::new().is_some_and(|mtm| NSApp(mtm).isActive()) {
            true
        } else {
            if let Some(mtm) = MainThreadMarker::new() {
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
                .insert(Deadline::<ActivationRetry>::from((
                    clock,
                    Duration::from_millis(50),
                )));
        } else if let Some(proxy) = &proxy {
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        }
    }
}

fn install_input_wake_monitor(
    proxy: Option<Res<EventLoopProxyWrapper>>,
    runtime: Option<Res<vmux_ecs::AsyncRuntime>>,
    cef_wake_policy: Res<MessageLoopWake>,
    pointer_inboxes: Query<&PointerInbox>,
    wheel_inboxes: Query<&WheelInbox>,
    window_inputs: NonSend<WindowInputInbox>,
    windowed_frames: Query<&vmux_browser::WindowedPageFrames>,
    mut handles: NonSendMut<NativeInputHandles>,
) {
    if DesktopEnvConfig::from(()).background {
        return;
    }
    let (Some(proxy), Ok(pointer_inbox), Ok(wheel_inbox)) =
        (proxy, pointer_inboxes.single(), wheel_inboxes.single())
    else {
        return;
    };
    let proxy = (**proxy).clone();
    let runtime = runtime.map(|rt| rt.clone()).unwrap_or_default();
    let wake = WakeThrottle::from((&runtime, move || {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }));
    let local = InputMonitor {
        pointer: PointerMonitor(pointer_inbox.clone()),
        wheel: WheelHistoryScroll(wheel_inbox.clone()),
        windows: window_inputs.clone(),
        cef_wake_policy: cef_wake_policy.clone(),
        wake: InputWake {
            windowed_frames: windowed_frames.iter().next().cloned().unwrap_or_default(),
            throttle: wake.clone(),
        },
    };
    let local_block = block2::RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        HandledNativeEvent::from((&local, event)).0
    });
    let global_pointer = pointer_inbox.clone();
    let global_window_inputs = window_inputs.clone();
    let global_wake = wake.clone();
    let global_block = block2::RcBlock::new(move |event: NonNull<NSEvent>| {
        let event_type = unsafe { event.as_ref() }.r#type();
        if event_type == NSEventType::LeftMouseUp {
            let _ = WindowInboxReset::from((&global_window_inputs, false));
        }
        let pressed = NSEvent::pressedMouseButtons();
        let _ = PointerMailboxUpdate::from((
            &global_pointer.0,
            PointerButtons {
                left: pressed & 1 != 0,
                right: pressed & (1 << 1) != 0,
                middle: pressed & (1 << 2) != 0,
            },
        ));
        let _ = WakeRequest::from((&global_wake, InputWake::MOUSE_MOVE_WAKE_INTERVAL));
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
        let _ = PointerMailboxUpdate::from((&pointer_inbox.0, true));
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
    pointers: Query<&PointerInbox>,
    window_inputs: NonSend<WindowInputInbox>,
    mut handles: NonSendMut<NativeInputHandles>,
) {
    let (Some(proxy), Ok(pointers)) = (proxy, pointers.single()) else {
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
            && let Some(window) =
                PointerWindow::from((&start_pointers.0, (&*object as *const AnyObject) as isize)).0
        {
            start_inputs.borrow_mut().extend([(window, true)]);
        }
        let _ = start_proxy.send_event(WinitUserEvent::WakeUp);
    });
    let end_proxy = (**proxy).clone();
    let end_pointers = pointers.clone();
    let end_inputs = window_inputs.clone();
    let end_block = block2::RcBlock::new(move |notification: NonNull<NSNotification>| {
        if let Some(object) = unsafe { notification.as_ref() }.object()
            && let Some(window) =
                PointerWindow::from((&end_pointers.0, (&*object as *const AnyObject) as isize)).0
        {
            end_inputs.borrow_mut().extend([(window, false)]);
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
    for token in [start_token, end_token] {
        if let Ok(token) = NotificationToken::try_from(token) {
            handles.observers.push(token.0);
        }
    }
}
