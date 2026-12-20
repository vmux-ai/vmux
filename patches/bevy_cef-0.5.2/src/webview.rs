use crate::cef_state::{
    CefConsoleSender, CefEvalResultSender, CefNetworkSender, MediaPermissionSender,
    WebviewCefStateSender,
};
use crate::common::{
    BinIpcEventRawSender, HistorySwipeEventSender, HostWindow, IpcEventRawSender,
    ResolvedWebviewUri, SnapshotResultSender, WebviewMaxFrameRate, WebviewNativeLiquidGlass,
    WebviewOpaqueWindowedBackground, WebviewSize, WebviewSource, WebviewTransparent,
    WebviewWindowed, WebviewWindowedNativeFocus,
};
use crate::core::prelude::*;
use crate::cursor_icon::SystemCursorIconSender;
use crate::loading_state::{WebviewCommittedNavigationSender, WebviewLoadingStateSender};
use crate::popup_state::WebviewPopupSender;
use crate::prelude::PreloadScripts;
use crate::prelude::PrivatePreloadScripts;
use crate::renderer_state::WebviewRendererTerminatedSender;
use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use bevy::window::{PrimaryWindow, Window};
use bevy::winit::WINIT_WINDOWS;
#[allow(deprecated)]
use raw_window_handle::HasRawWindowHandle;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, Instant};

#[derive(Resource, Clone)]
struct TextureWakeCallback(Option<TextureWake>);

#[derive(Resource, Clone)]
struct TextureWakeMinInterval(Arc<(Mutex<Duration>, Condvar)>);

impl Default for TextureWakeMinInterval {
    fn default() -> Self {
        Self(Arc::new((
            Mutex::new(windowless_frame_interval_from_frame_rate(
                DEFAULT_WINDOWLESS_FRAME_RATE,
            )),
            Condvar::new(),
        )))
    }
}

impl TextureWakeMinInterval {
    fn set_min_interval(&self, interval: Duration) {
        let mut guard = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        let shortened = interval < *guard;
        *guard = interval;
        if shortened {
            self.0.1.notify_all();
        }
    }

    #[cfg(test)]
    fn min_interval(&self) -> Duration {
        *self.0.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait_remaining(&self, last_fire: Instant) {
        let mut guard = self.0.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let elapsed = Instant::now().saturating_duration_since(last_fire);
            if elapsed >= *guard {
                break;
            }
            let remaining = *guard - elapsed;
            let (next, result) = self
                .0
                .1
                .wait_timeout(guard, remaining)
                .unwrap_or_else(|e| e.into_inner());
            guard = next;
            if result.timed_out() {
                break;
            }
        }
    }
}

pub mod prelude {
    pub use crate::common::*;
    pub use crate::webview::{CefSystems, RequestCloseDevtool, RequestShowDevTool, WebviewPlugin};
}

/// A Trigger event to request showing the developer tools in a webview.
///
/// When you want to close the developer tools, use [`RequestCloseDevtool`].
///
/// ```rust
/// use bevy::prelude::*;
/// use bevy_cef::prelude::*;
///
/// #[derive(Component)]
/// struct DebugWebview;
///
/// fn show_devtool_system(mut commands: Commands, webviews: Query<Entity, With<DebugWebview>>) {
///     let entity = webviews.single().unwrap();
///     commands.entity(entity).trigger(|webview| RequestShowDevTool { webview });
/// }
/// ```
#[derive(Reflect, Debug, Copy, Clone, Serialize, Deserialize, EntityEvent)]
#[reflect(Serialize, Deserialize)]
pub struct RequestShowDevTool {
    #[event_target]
    pub webview: Entity,
}

/// A Trigger event to request closing the developer tools in a webview.
///
/// When showing the devtool, use [`RequestShowDevTool`] instead.
///
/// ```rust
/// use bevy::prelude::*;
/// use bevy_cef::prelude::*;
///
/// #[derive(Component)]
/// struct DebugWebview;
///
/// fn close_devtool_system(mut commands: Commands, webviews: Query<Entity, With<DebugWebview>>) {
///     let entity = webviews.single().unwrap();
///     commands.entity(entity).trigger(|webview| RequestCloseDevtool { webview });
/// }
/// ```
#[derive(Reflect, Debug, Copy, Clone, Serialize, Deserialize, EntityEvent)]
#[reflect(Serialize, Deserialize)]
pub struct RequestCloseDevtool {
    #[event_target]
    pub webview: Entity,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum CefSystems {
    /// Runs [`create_webview`], [`resize`], and [`navigate_on_source_change`].
    /// Order your spawn systems *before* this set so newly created browser entities
    /// are picked up in the same frame.
    CreateAndResize,
    /// Runs [`close_all_browsers_then_cef_shutdown`] in `Last` when [`AppExit`] is emitted.
    /// Order persistence flushes *before* this set so webviews are still present during save.
    Shutdown,
}

pub struct WebviewPlugin;

impl Plugin for WebviewPlugin {
    fn build(&self, app: &mut App) {
        let texture_wake_policy = TextureWakeMinInterval::default();
        let (texture_wake, control_wake) = app
            .world()
            .get_resource::<bevy::winit::EventLoopProxyWrapper>()
            .map(|wrapper| {
                let throttled = spawn_texture_wake_throttler(wrapper, texture_wake_policy.clone());
                let proxy = (**wrapper).clone();
                let immediate: TextureWake = Arc::new(move || {
                    let _ = proxy.send_event(bevy::winit::WinitUserEvent::WakeUp);
                });
                (Some(throttled), Some(immediate))
            })
            .unwrap_or((None, None));
        let mut browsers = Browsers::default();
        browsers.set_control_wake(control_wake);
        app.register_type::<RequestShowDevTool>()
            .init_resource::<CefDiskProfileRoot>()
            .insert_non_send(browsers)
            .insert_resource(TextureWakeCallback(texture_wake))
            .insert_resource(texture_wake_policy)
            .add_systems(
                Update,
                (
                    resize.run_if(any_resized),
                    create_webview,
                    navigate_on_source_change,
                )
                    .chain()
                    .run_if(not(on_message::<AppExit>))
                    .in_set(CefSystems::CreateAndResize),
            )
            .add_systems(
                Update,
                sync_windowless_frame_rate.after(CefSystems::CreateAndResize),
            )
            .add_observer(apply_request_show_devtool)
            .add_observer(apply_request_close_devtool);

        app.world_mut()
            .register_component_hooks::<WebviewSource>()
            .on_despawn(|mut world: DeferredWorld, ctx: HookContext| {
                world.non_send_mut::<Browsers>().close(&ctx.entity);
            });
    }
}

fn any_resized(webviews: Query<Entity, Changed<WebviewSize>>) -> bool {
    !webviews.is_empty()
}

fn sync_windowless_frame_rate(
    browsers: NonSend<Browsers>,
    texture_wake_policy: Res<TextureWakeMinInterval>,
    webviews: Query<
        (Entity, Option<&HostWindow>, Option<&WebviewMaxFrameRate>),
        With<WebviewSource>,
    >,
    windows: Query<&Window>,
    primary_window: Query<Entity, With<PrimaryWindow>>,
) {
    WINIT_WINDOWS.with(|winit_windows| {
        let winit_windows = winit_windows.borrow();
        let mut min_interval = None::<Duration>;
        for (entity, host_window, max_frame_rate) in webviews.iter() {
            let window_entity = host_window
                .map(|h| h.0)
                .or_else(|| primary_window.single().ok());
            let refresh_rate_millihertz = window_entity
                .and_then(|e| winit_windows.get_window(e))
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.refresh_rate_millihertz());
            let (visible, focused) = window_entity
                .and_then(|e| windows.get(e).ok())
                .map(|w| (w.visible, w.focused))
                .unwrap_or((true, true));
            let mut windowless_frame_rate = Browsers::effective_windowless_frame_rate(
                windowless_frame_rate_from_refresh_millihertz(refresh_rate_millihertz),
                visible,
                focused,
            );
            if let Some(cap) = max_frame_rate {
                windowless_frame_rate = windowless_frame_rate.min(cap.0.max(1));
            }
            let frame_interval = windowless_frame_interval_from_frame_rate(windowless_frame_rate);
            min_interval = Some(
                min_interval
                    .map(|current| current.min(frame_interval))
                    .unwrap_or(frame_interval),
            );
            browsers.set_windowless_frame_rate(&entity, windowless_frame_rate);
        }
        if let Some(interval) = min_interval {
            texture_wake_policy.set_min_interval(interval);
        }
    });
}

fn spawn_texture_wake_throttler(
    wrapper: &bevy::winit::EventLoopProxyWrapper,
    policy: TextureWakeMinInterval,
) -> TextureWake {
    let proxy = (**wrapper).clone();
    let (tx, rx) = mpsc::channel::<()>();
    std::thread::Builder::new()
        .name("cef-texture-wake-throttle".into())
        .spawn(move || {
            let mut last_fire: Option<Instant> = None;
            while rx.recv().is_ok() {
                if let Some(t) = last_fire {
                    policy.wait_remaining(t);
                }
                while rx.try_recv().is_ok() {}
                let _ = proxy.send_event(bevy::winit::WinitUserEvent::WakeUp);
                last_fire = Some(Instant::now());
            }
        })
        .expect("failed to spawn cef-texture-wake-throttle thread");

    std::sync::Arc::new(move || {
        let _ = tx.send(());
    }) as TextureWake
}

fn shared_texture_enabled(windowed: bool) -> bool {
    !windowed
}

fn opaque_windowed_background_color(mode: CefColorMode) -> u32 {
    match mode {
        CefColorMode::Light => 0xFFF0F0F0,
        CefColorMode::Dark | CefColorMode::System => 0xFF141414,
    }
}

fn webview_background_color(
    windowed: bool,
    opaque_windowed_background: bool,
    transparent: bool,
    mode: CefColorMode,
) -> Option<u32> {
    if windowed && opaque_windowed_background {
        Some(opaque_windowed_background_color(mode))
    } else if transparent {
        Some(0x00000000)
    } else {
        None
    }
}

fn collect_preload_scripts(
    initialize_scripts: &PreloadScripts,
    private_initialize_scripts: Option<&PrivatePreloadScripts>,
) -> Vec<String> {
    initialize_scripts
        .0
        .iter()
        .chain(
            private_initialize_scripts
                .into_iter()
                .flat_map(|scripts| scripts.0.iter()),
        )
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn create_webview(
    mut commands: Commands,
    mut browsers: NonSendMut<Browsers>,
    cef_settings: (
        Res<CefDiskProfileRoot>,
        Res<CefAcceptLanguageList>,
        Res<CefColorScheme>,
    ),
    requester: Res<Requester>,
    ipc_event_sender: Res<IpcEventRawSender>,
    bin_ipc_event_sender: Res<BinIpcEventRawSender>,
    snapshot_result_sender: Res<SnapshotResultSender>,
    cursor_icon_sender: Res<SystemCursorIconSender>,
    loading_state_sender: Res<WebviewLoadingStateSender>,
    committed_nav_sender: Res<WebviewCommittedNavigationSender>,
    cef_senders: (
        Res<WebviewCefStateSender>,
        Res<MediaPermissionSender>,
        Res<WebviewRendererTerminatedSender>,
        Option<Res<crate::common::CefShutdownState>>,
        Res<HistorySwipeEventSender>,
        Res<CefConsoleSender>,
        Res<CefNetworkSender>,
        Res<CefEvalResultSender>,
    ),
    popup_sender: Res<WebviewPopupSender>,
    render_callbacks: Res<TextureWakeCallback>,
    webviews: Query<
        (
            Entity,
            &ResolvedWebviewUri,
            &WebviewSize,
            &PreloadScripts,
            Option<&WebviewMaxFrameRate>,
            Option<&PrivatePreloadScripts>,
            Option<&HostWindow>,
            Has<WebviewTransparent>,
            Has<WebviewWindowed>,
            Has<WebviewNativeLiquidGlass>,
            Has<WebviewOpaqueWindowedBackground>,
            Has<WebviewWindowedNativeFocus>,
            Has<BinIpcBlocked>,
        ),
        With<ResolvedWebviewUri>,
    >,
    windows: Query<&Window>,
    primary_window: Query<Entity, With<PrimaryWindow>>,
) {
    if cef_senders.3.is_some_and(|state| state.started()) {
        return;
    }
    WINIT_WINDOWS.with(|winit_windows| {
        let winit_windows = winit_windows.borrow();
        for (
            entity,
            uri,
            size,
            initialize_scripts,
            max_frame_rate,
            private_initialize_scripts,
            host_window,
            transparent,
            windowed,
            native_liquid_glass,
            opaque_windowed_background,
            windowed_native_focus,
            bin_ipc_blocked,
        ) in webviews.iter()
        {
            if browsers.has_browser(entity) {
                continue;
            }
            let window_entity = host_window
                .map(|h| h.0)
                .or_else(|| primary_window.single().ok());
            let device_scale_factor = window_entity
                .and_then(|e| windows.get(e).ok())
                .map(|w| w.resolution.scale_factor())
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            let initialize_scripts =
                collect_preload_scripts(initialize_scripts, private_initialize_scripts);
            let winit_window = window_entity.and_then(|e| winit_windows.get_window(e));
            let refresh_rate_millihertz = winit_window
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.refresh_rate_millihertz());
            let mut windowless_frame_rate =
                windowless_frame_rate_from_refresh_millihertz(refresh_rate_millihertz);
            if let Some(cap) = max_frame_rate {
                windowless_frame_rate = windowless_frame_rate.min(cap.0.max(1));
            }
            let host_window = winit_window.and_then(|w| {
                #[allow(deprecated)]
                w.raw_window_handle().ok()
            });
            if windowed && host_window.is_none() {
                continue;
            }
            let background_color = webview_background_color(
                windowed,
                opaque_windowed_background,
                transparent,
                cef_settings.2.0,
            );
            browsers.create_browser(
                entity,
                &uri.0,
                size.0,
                device_scale_factor,
                requester.clone(),
                ipc_event_sender.0.clone(),
                bin_ipc_event_sender.0.clone(),
                cef_senders.4.0.clone(),
                snapshot_result_sender.0.clone(),
                cursor_icon_sender.clone(),
                loading_state_sender.0.clone(),
                committed_nav_sender.0.clone(),
                cef_senders.0.0.clone(),
                cef_senders.5.0.clone(),
                cef_senders.6.0.clone(),
                cef_senders.7.0.clone(),
                cef_senders.1.0.clone(),
                popup_sender.0.clone(),
                cef_senders.2.0.clone(),
                render_callbacks.0.clone(),
                &initialize_scripts,
                host_window,
                cef_settings.0.0.as_deref(),
                &cef_settings.1.0,
                background_color,
                windowless_frame_rate,
                windowed,
                shared_texture_enabled(windowed),
                native_liquid_glass,
                windowed && windowed_native_focus,
                bin_ipc_blocked,
            );
            if let Some((generation, revision, epoch)) = browsers.bin_ipc_context(&entity) {
                commands.entity(entity).insert((
                    BinIpcSurfaceGeneration(generation),
                    BinIpcNavigationRevision(revision),
                    BinIpcEpoch(epoch),
                ));
            }
        }
    });
}

fn navigate_on_source_change(
    browsers: NonSend<Browsers>,
    webviews: Query<(Entity, &ResolvedWebviewUri), Changed<ResolvedWebviewUri>>,
    added: Query<Entity, Added<ResolvedWebviewUri>>,
    mut commands: Commands,
) {
    for (entity, uri) in webviews.iter() {
        if added.contains(entity) {
            continue;
        }
        if let Some((generation, revision)) = browsers.navigate(&entity, &uri.0) {
            commands.entity(entity).insert((
                BinIpcSurfaceGeneration(generation),
                BinIpcNavigationRevision(revision),
            ));
        }
    }
}

fn resize(
    browsers: NonSend<Browsers>,
    webviews: Query<(Entity, &WebviewSize), Changed<WebviewSize>>,
    host_window: Query<&HostWindow>,
    windows: Query<&Window>,
    primary_window: Query<Entity, With<PrimaryWindow>>,
) {
    for (webview, size) in webviews.iter() {
        let window_entity = host_window
            .get(webview)
            .ok()
            .map(|h| h.0)
            .or_else(|| primary_window.single().ok());
        let device_scale_factor = window_entity
            .and_then(|e| windows.get(e).ok())
            .map(|w| w.resolution.scale_factor())
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or(1.0);
        browsers.resize(&webview, size.0, device_scale_factor);
    }
}

fn apply_request_show_devtool(trigger: On<RequestShowDevTool>, browsers: NonSend<Browsers>) {
    browsers.show_devtool(&trigger.webview);
}

fn apply_request_close_devtool(trigger: On<RequestCloseDevtool>, browsers: NonSend<Browsers>) {
    browsers.close_devtools(&trigger.webview);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texture_wake_throttle_defaults_to_120hz_interval() {
        assert_eq!(
            TextureWakeMinInterval::default().min_interval(),
            windowless_frame_interval_from_frame_rate(DEFAULT_WINDOWLESS_FRAME_RATE)
        );
    }

    #[test]
    fn shared_textures_feed_every_windowless_webview() {
        assert!(shared_texture_enabled(false));
        assert!(!shared_texture_enabled(true));
    }

    #[test]
    fn opaque_windowed_background_follows_the_resolved_scheme() {
        assert_eq!(
            opaque_windowed_background_color(CefColorMode::Light),
            0xFFF0F0F0
        );
        assert_eq!(
            opaque_windowed_background_color(CefColorMode::Dark),
            0xFF141414
        );
        assert_eq!(
            opaque_windowed_background_color(CefColorMode::System),
            0xFF141414
        );
    }

    #[test]
    fn shortening_texture_wake_interval_interrupts_wait() {
        let policy = TextureWakeMinInterval::default();
        policy.set_min_interval(Duration::from_secs(5));
        let waiter_policy = policy.clone();
        let start = Instant::now();
        let handle = std::thread::spawn(move || {
            waiter_policy.wait_remaining(start);
        });
        std::thread::sleep(Duration::from_millis(20));
        policy.set_min_interval(Duration::from_millis(1));
        handle.join().unwrap();
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
