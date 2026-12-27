use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, AppExit, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{
    Added, ApplyDeferred, Changed, Commands, Entity, EntityEvent, Has, IntoScheduleConfigs,
    NonSend, NonSendMut, On, Query, Res, SystemSet, With,
};
use bevy_ecs::schedule::common_conditions::{not, on_message};
use bevy_ecs::system::SystemParam;
use bevy_ecs::world::DeferredWorld;
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use bevy_window::{PrimaryWindow, Window};
use bevy_winit::{EventLoopProxyWrapper, WINIT_WINDOWS, WinitUserEvent};
use raw_window_handle::HasWindowHandle;
use serde::{Deserialize, Serialize};

use crate::browser_process::browsers::{
    BrowserSenders, CreateBrowserParams, bin_ipc_context, close_devtools, create_browser,
    effective_windowless_frame_rate, navigate, new_browsers, set_control_wake,
    set_windowless_frame_rate, show_devtool,
};
use crate::browser_process::custom_scheme::{CefRequestSender, RawMediaRequestSender};
use crate::browser_process::permission_handler::PendingMediaPermissions;
use crate::cef_state::{
    CefConsoleSender, CefEvalResultSender, CefNetworkSender, MediaPermissionSender,
    WebviewCefStateSender,
};
use crate::common::{
    BinIpcEventRawSender, HistorySwipeEventSender, HostWindow, IpcEventRawSender, PreloadScripts,
    PrivatePreloadScripts, ResolvedWebviewUri, ShutdownCefState, SnapshotResultSender,
    WebviewMaxFrameRate, WebviewNativeLiquidGlass, WebviewOpaqueWindowedBackground, WebviewSize,
    WebviewSource, WebviewTransparent, WebviewWindowed, WebviewWindowedNativeFocus,
};
use crate::core::prelude::{
    BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
    CefAcceptLanguageList, CefColorMode, CefColorScheme, CefDiskProfileEnvConfig, TextureWake,
    windowless_frame_interval_from_frame_rate, windowless_frame_rate_from_refresh_millihertz,
};
use crate::cursor_icon::SystemCursorIconSender;
use crate::embedded_page::CefEmbeddedPageEnvConfig;
use crate::loading_state::{WebviewCommittedNavigationSender, WebviewLoadingStateSender};
use crate::popup_state::WebviewPopupSender;
use crate::renderer_state::WebviewRendererTerminatedSender;
use crate::webview_wake::{
    TextureCallbackWake, TextureIntervalWake, set_texture_wake_min_interval,
    spawn_texture_wake_throttler,
};

pub mod prelude {
    pub use crate::common::*;
    pub use crate::webview::{CefSystems, RequestCloseDevtool, RequestShowDevTool, WebviewPlugin};
}

#[derive(Reflect, Debug, Copy, Clone, Serialize, Deserialize, EntityEvent)]
#[reflect(Serialize, Deserialize)]
pub struct RequestShowDevTool {
    #[event_target]
    pub webview: Entity,
}

#[derive(Reflect, Debug, Copy, Clone, Serialize, Deserialize, EntityEvent)]
#[reflect(Serialize, Deserialize)]
pub struct RequestCloseDevtool {
    #[event_target]
    pub webview: Entity,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum CefSystems {
    CreateAndResize,
    Shutdown,
}

pub struct WebviewPlugin;

impl Plugin for WebviewPlugin {
    fn build(&self, app: &mut App) {
        let mut texture_wake_policy = TextureIntervalWake::default();
        let (texture_wake, control_wake) = app
            .world()
            .get_resource::<EventLoopProxyWrapper>()
            .map(|wrapper| {
                let (throttled, signal_tx) = spawn_texture_wake_throttler(
                    wrapper,
                    Arc::clone(&texture_wake_policy.min_interval_nanos),
                );
                texture_wake_policy.signal_tx = Some(signal_tx);
                let proxy = (**wrapper).clone();
                let immediate: TextureWake = Arc::new(move || {
                    let _ = proxy.send_event(WinitUserEvent::WakeUp);
                });
                (Some(throttled), Some(immediate))
            })
            .unwrap_or((None, None));
        let embedded_config = app
            .world()
            .get_resource::<CefEmbeddedPageEnvConfig>()
            .cloned()
            .unwrap_or_default();
        let permissions = app
            .world()
            .get_non_send::<PendingMediaPermissions>()
            .cloned()
            .unwrap_or_default();
        let mut browsers = new_browsers(embedded_config, permissions);
        set_control_wake(&mut browsers, control_wake);
        app.register_type::<RequestShowDevTool>()
            .init_resource::<CefDiskProfileEnvConfig>()
            .insert_non_send(browsers)
            .insert_resource(TextureCallbackWake(texture_wake))
            .insert_resource(texture_wake_policy)
            .add_systems(
                Update,
                (
                    resize.run_if(any_resized),
                    create_webview,
                    ApplyDeferred,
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
    texture_wake_policy: Res<TextureIntervalWake>,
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
                .map(|host| host.0)
                .or_else(|| primary_window.single().ok());
            let refresh_rate_millihertz = window_entity
                .and_then(|e| winit_windows.get_window(e))
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.refresh_rate_millihertz());
            let (visible, focused) = window_entity
                .and_then(|e| windows.get(e).ok())
                .map(|w| (w.visible, w.focused))
                .unwrap_or((true, true));
            let mut windowless_frame_rate = effective_windowless_frame_rate(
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
            set_windowless_frame_rate(&browsers, &entity, windowless_frame_rate);
        }
        if let Some(interval) = min_interval {
            set_texture_wake_min_interval(&texture_wake_policy, interval);
        }
    });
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

#[derive(SystemParam)]
struct CefIpcSenders<'w> {
    requester: Res<'w, CefRequestSender>,
    raw_media_requester: Res<'w, RawMediaRequestSender>,
    ipc_event: Res<'w, IpcEventRawSender>,
    bin_ipc_event: Res<'w, BinIpcEventRawSender>,
    history_swipe: Res<'w, HistorySwipeEventSender>,
    snapshot_result: Res<'w, SnapshotResultSender>,
    cursor_icon: Res<'w, SystemCursorIconSender>,
    loading_state: Res<'w, WebviewLoadingStateSender>,
}

#[derive(SystemParam)]
struct CefEventSenders<'w> {
    committed_nav: Res<'w, WebviewCommittedNavigationSender>,
    cef_state: Res<'w, WebviewCefStateSender>,
    console: Res<'w, CefConsoleSender>,
    network: Res<'w, CefNetworkSender>,
    eval: Res<'w, CefEvalResultSender>,
    media_permission: Res<'w, MediaPermissionSender>,
    popup: Res<'w, WebviewPopupSender>,
    renderer_terminated: Res<'w, WebviewRendererTerminatedSender>,
}

fn snapshot_senders(ipc: &CefIpcSenders<'_>, events: &CefEventSenders<'_>) -> BrowserSenders {
    BrowserSenders {
        requester: ipc.requester.clone(),
        raw_media_requester: ipc.raw_media_requester.clone(),
        ipc_event: ipc.ipc_event.0.clone(),
        bin_ipc_event: ipc.bin_ipc_event.0.clone(),
        history_swipe: ipc.history_swipe.0.clone(),
        snapshot_result: ipc.snapshot_result.0.clone(),
        system_cursor_icon: (*ipc.cursor_icon).clone(),
        loading_state: ipc.loading_state.0.clone(),
        committed_nav: events.committed_nav.0.clone(),
        cef_state: events.cef_state.0.clone(),
        console: events.console.0.clone(),
        network: events.network.0.clone(),
        eval: events.eval.0.clone(),
        media_permission: events.media_permission.0.clone(),
        popup: events.popup.0.clone(),
        renderer_terminated: events.renderer_terminated.0.clone(),
    }
}

#[derive(SystemParam)]
struct CefCreateContext<'w, 's> {
    disk_profile: Res<'w, CefDiskProfileEnvConfig>,
    accept_languages: Query<'w, 's, &'static CefAcceptLanguageList>,
    color_schemes: Query<'w, 's, &'static CefColorScheme>,
    shutdown: Option<Res<'w, ShutdownCefState>>,
    render_callbacks: Res<'w, TextureCallbackWake>,
    windows: Query<'w, 's, &'static Window>,
    primary_window: Query<'w, 's, Entity, With<PrimaryWindow>>,
}

type CreateWebviewItem<'a> = (
    Entity,
    &'a ResolvedWebviewUri,
    &'a WebviewSize,
    &'a PreloadScripts,
    Option<&'a WebviewMaxFrameRate>,
    Option<&'a PrivatePreloadScripts>,
    Option<&'a HostWindow>,
    Has<WebviewTransparent>,
    Has<WebviewWindowed>,
    Has<WebviewNativeLiquidGlass>,
    Has<WebviewOpaqueWindowedBackground>,
    Has<WebviewWindowedNativeFocus>,
    Has<BinIpcBlocked>,
);

fn create_webview(
    mut commands: Commands,
    mut browsers: NonSendMut<Browsers>,
    ipc_senders: CefIpcSenders,
    event_senders: CefEventSenders,
    ctx: CefCreateContext,
    webviews: Query<CreateWebviewItem, With<ResolvedWebviewUri>>,
) {
    if ctx.shutdown.as_deref().is_some_and(|state| state.started) {
        return;
    }
    let accept_language_list = ctx
        .accept_languages
        .iter()
        .next()
        .map(|lang| lang.0.as_str())
        .unwrap_or_default();
    let color_mode = ctx
        .color_schemes
        .iter()
        .next()
        .map(|scheme| scheme.0)
        .unwrap_or_default();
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
                .map(|host| host.0)
                .or_else(|| ctx.primary_window.single().ok());
            let device_scale_factor = window_entity
                .and_then(|e| ctx.windows.get(e).ok())
                .map(|w| w.resolution.scale_factor())
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            let scripts = collect_preload_scripts(initialize_scripts, private_initialize_scripts);
            let winit_window = window_entity.and_then(|e| winit_windows.get_window(e));
            let refresh_rate_millihertz = winit_window
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.refresh_rate_millihertz());
            let mut windowless_frame_rate =
                windowless_frame_rate_from_refresh_millihertz(refresh_rate_millihertz);
            if let Some(cap) = max_frame_rate {
                windowless_frame_rate = windowless_frame_rate.min(cap.0.max(1));
            }
            let host_handle =
                winit_window.and_then(|w| w.window_handle().ok().map(|handle| handle.as_raw()));
            if windowed && host_handle.is_none() {
                continue;
            }
            let background_color = webview_background_color(
                windowed,
                opaque_windowed_background,
                transparent,
                color_mode,
            );
            create_browser(
                &mut browsers,
                CreateBrowserParams {
                    webview: entity,
                    uri: &uri.0,
                    webview_size: size.0,
                    device_scale_factor,
                    senders: snapshot_senders(&ipc_senders, &event_senders),
                    texture_wake: ctx.render_callbacks.0.clone(),
                    initialize_scripts: &scripts,
                    window_handle: host_handle,
                    disk_profile_root: ctx.disk_profile.0.as_deref(),
                    accept_language_list,
                    background_color,
                    windowless_frame_rate,
                    windowed,
                    shared_texture: shared_texture_enabled(windowed),
                    native_liquid_glass,
                    allow_native_focus: windowed && windowed_native_focus,
                    bin_ipc_blocked,
                },
            );
            if let Some((generation, revision, epoch)) = bin_ipc_context(&browsers, &entity) {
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
        if let Some((generation, revision)) = navigate(&browsers, &entity, &uri.0) {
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
            .map(|host| host.0)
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
    show_devtool(&browsers, &trigger.webview);
}

fn apply_request_close_devtool(trigger: On<RequestCloseDevtool>, browsers: NonSend<Browsers>) {
    close_devtools(&browsers, &trigger.webview);
}

#[cfg(test)]
mod tests {
    use super::{opaque_windowed_background_color, shared_texture_enabled};
    use crate::core::prelude::CefColorMode;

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
}
