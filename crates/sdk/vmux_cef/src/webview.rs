use std::sync::Arc;
use std::time::Duration;

use bevy_app::{App, AppExit, Plugin, Update};
use bevy_ecs::lifecycle::HookContext;
use bevy_ecs::prelude::{
    Added, ApplyDeferred, Changed, Commands, Entity, EntityEvent, Has, IntoScheduleConfigs,
    NonSend, NonSendMut, On, Or, Query, Res, SystemSet, With,
};
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::common_conditions::{not, on_message};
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
use crate::browser_process::custom_scheme::{RawMediaRequestSender, SchemeRequestSender};
use crate::browser_process::permission_handler::PendingMediaPermissions;
use crate::browser_process::{close_browser, has_browser, resize_browser};
use crate::cef_state::{
    ConsoleSender, EvalResultSender, MediaPermissionSender, NetworkSender, WebviewCefStateSender,
};
use crate::common::{
    BinIpcEventRawSender, HistorySwipeEventSender, HostWindow, IpcEventRawSender, PreloadScripts,
    PrivatePreloadScripts, ResolvedWebviewUri, ShutdownCefState, SnapshotResultSender,
    WebviewMaxFrameRate, WebviewNativeLiquidGlass, WebviewOpaqueWindowedBackground, WebviewSize,
    WebviewSource, WebviewTransparent, WebviewWindowed, WebviewWindowedNativeFocus,
};
use crate::core::prelude::{
    AcceptLanguageList, BinIpcBlocked, BinIpcEpoch, BinIpcNavigationRevision,
    BinIpcSurfaceGeneration, Browsers, ColorMode, ColorScheme, DiskProfileEnvConfig, TextureWake,
    windowless_frame_interval_from_frame_rate, windowless_frame_rate_from_refresh_millihertz,
};
use crate::cursor_icon::SystemCursorIconSender;
use crate::embedded_page::EmbeddedPageEnvConfig;
use crate::loading_state::{WebviewCommittedNavigationSender, WebviewLoadingStateSender};
use crate::popup_state::WebviewPopupSender;
use crate::renderer_state::WebviewRendererTerminatedSender;
use crate::webview_wake::{
    TextureCallbackWake, TextureIntervalWake, set_texture_wake_min_interval,
    spawn_texture_wake_throttler,
};

pub mod prelude {
    pub use crate::common::*;
    pub use crate::webview::{RequestCloseDevtool, RequestShowDevTool, WebviewPlugin, WebviewSet};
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
pub enum WebviewSet {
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
            .get_resource::<EmbeddedPageEnvConfig>()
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
            .init_resource::<DiskProfileEnvConfig>()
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
                    .in_set(WebviewSet::CreateAndResize),
            )
            .add_systems(
                Update,
                sync_windowless_frame_rate.after(WebviewSet::CreateAndResize),
            )
            .add_observer(apply_request_show_devtool)
            .add_observer(apply_request_close_devtool);

        app.world_mut()
            .register_component_hooks::<WebviewSource>()
            .on_despawn(|mut world: DeferredWorld, ctx: HookContext| {
                close_browser(&mut world.non_send_mut::<Browsers>(), &ctx.entity);
            });
    }

    fn finish(&self, app: &mut App) {
        let world = app.world();
        let senders = (|| {
            Some(BrowserSenders {
                requester: world.get_resource::<SchemeRequestSender>()?.clone(),
                raw_media_requester: world.get_resource::<RawMediaRequestSender>()?.clone(),
                ipc_event: world.get_resource::<IpcEventRawSender>()?.0.clone(),
                bin_ipc_event: world.get_resource::<BinIpcEventRawSender>()?.0.clone(),
                history_swipe: world.get_resource::<HistorySwipeEventSender>()?.0.clone(),
                snapshot_result: world.get_resource::<SnapshotResultSender>()?.0.clone(),
                system_cursor_icon: world.get_resource::<SystemCursorIconSender>()?.0.clone(),
                loading_state: world.get_resource::<WebviewLoadingStateSender>()?.0.clone(),
                committed_nav: world
                    .get_resource::<WebviewCommittedNavigationSender>()?
                    .0
                    .clone(),
                cef_state: world.get_resource::<WebviewCefStateSender>()?.0.clone(),
                console: world.get_resource::<ConsoleSender>()?.0.clone(),
                network: world.get_resource::<NetworkSender>()?.0.clone(),
                eval: world.get_resource::<EvalResultSender>()?.0.clone(),
                media_permission: world.get_resource::<MediaPermissionSender>()?.0.clone(),
                popup: world.get_resource::<WebviewPopupSender>()?.0.clone(),
                renderer_terminated: world
                    .get_resource::<WebviewRendererTerminatedSender>()?
                    .0
                    .clone(),
            })
        })();
        if let Some(senders) = senders
            && let Some(mut browsers) = app.world_mut().get_non_send_mut::<Browsers>()
        {
            browsers.senders = Some(senders);
        }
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

fn opaque_windowed_background_color(mode: ColorMode) -> u32 {
    match mode {
        ColorMode::Light => 0xFFF0F0F0,
        ColorMode::Dark | ColorMode::System => 0xFF141414,
    }
}

fn webview_background_color(
    windowed: bool,
    opaque_windowed_background: bool,
    transparent: bool,
    mode: ColorMode,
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

#[derive(QueryData)]
struct CreateWebviewData {
    entity: Entity,
    uri: &'static ResolvedWebviewUri,
    size: &'static WebviewSize,
    initialize_scripts: &'static PreloadScripts,
    max_frame_rate: Option<&'static WebviewMaxFrameRate>,
    private_initialize_scripts: Option<&'static PrivatePreloadScripts>,
    host_window: Option<&'static HostWindow>,
    transparent: Has<WebviewTransparent>,
    windowed: Has<WebviewWindowed>,
    native_liquid_glass: Has<WebviewNativeLiquidGlass>,
    opaque_windowed_background: Has<WebviewOpaqueWindowedBackground>,
    windowed_native_focus: Has<WebviewWindowedNativeFocus>,
    bin_ipc_blocked: Has<BinIpcBlocked>,
}

fn create_webview(
    mut commands: Commands,
    mut browsers: NonSendMut<Browsers>,
    disk_profile: Res<DiskProfileEnvConfig>,
    render_callbacks: Res<TextureCallbackWake>,
    shutdown: Option<Res<ShutdownCefState>>,
    globals: Query<
        (Option<&AcceptLanguageList>, Option<&ColorScheme>),
        Or<(With<AcceptLanguageList>, With<ColorScheme>)>,
    >,
    windows: Query<(Entity, &Window, Has<PrimaryWindow>)>,
    webviews: Query<CreateWebviewData>,
) {
    if shutdown.as_deref().is_some_and(|state| state.started) {
        return;
    }
    let Some(senders) = browsers.senders.clone() else {
        return;
    };
    let mut accept_language_list = "";
    let mut color_mode = ColorMode::default();
    let mut found_lang = false;
    let mut found_color = false;
    for (lang, scheme) in &globals {
        if !found_lang && let Some(lang) = lang {
            accept_language_list = lang.0.as_str();
            found_lang = true;
        }
        if !found_color && let Some(scheme) = scheme {
            color_mode = scheme.0;
            found_color = true;
        }
    }
    let mut primary_iter = windows
        .iter()
        .filter_map(|(entity, _, is_primary)| is_primary.then_some(entity));
    let primary_window = match (primary_iter.next(), primary_iter.next()) {
        (Some(entity), None) => Some(entity),
        _ => None,
    };
    WINIT_WINDOWS.with(|winit_windows| {
        let winit_windows = winit_windows.borrow();
        for view in webviews.iter() {
            if has_browser(&browsers, view.entity) {
                continue;
            }
            let window_entity = view.host_window.map(|host| host.0).or(primary_window);
            let device_scale_factor = window_entity
                .and_then(|e| windows.get(e).ok())
                .map(|(_, w, _)| w.resolution.scale_factor())
                .filter(|s| s.is_finite() && *s > 0.0)
                .unwrap_or(1.0);
            let scripts =
                collect_preload_scripts(view.initialize_scripts, view.private_initialize_scripts);
            let winit_window = window_entity.and_then(|e| winit_windows.get_window(e));
            let refresh_rate_millihertz = winit_window
                .and_then(|window| window.current_monitor())
                .and_then(|monitor| monitor.refresh_rate_millihertz());
            let mut windowless_frame_rate =
                windowless_frame_rate_from_refresh_millihertz(refresh_rate_millihertz);
            if let Some(cap) = view.max_frame_rate {
                windowless_frame_rate = windowless_frame_rate.min(cap.0.max(1));
            }
            let host_handle =
                winit_window.and_then(|w| w.window_handle().ok().map(|handle| handle.as_raw()));
            if view.windowed && host_handle.is_none() {
                continue;
            }
            let background_color = webview_background_color(
                view.windowed,
                view.opaque_windowed_background,
                view.transparent,
                color_mode,
            );
            create_browser(
                &mut browsers,
                CreateBrowserParams {
                    webview: view.entity,
                    uri: &view.uri.0,
                    webview_size: view.size.0,
                    device_scale_factor,
                    senders: senders.clone(),
                    texture_wake: render_callbacks.0.clone(),
                    initialize_scripts: &scripts,
                    window_handle: host_handle,
                    disk_profile_root: disk_profile.0.as_deref(),
                    accept_language_list,
                    background_color,
                    windowless_frame_rate,
                    windowed: view.windowed,
                    shared_texture: shared_texture_enabled(view.windowed),
                    native_liquid_glass: view.native_liquid_glass,
                    allow_native_focus: view.windowed && view.windowed_native_focus,
                    bin_ipc_blocked: view.bin_ipc_blocked,
                },
            );
            if let Some((generation, revision, epoch)) = bin_ipc_context(&browsers, &view.entity) {
                commands.entity(view.entity).insert((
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
        resize_browser(&browsers, &webview, size.0, device_scale_factor);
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
    use crate::core::prelude::ColorMode;

    #[test]
    fn shared_textures_feed_every_windowless_webview() {
        assert!(shared_texture_enabled(false));
        assert!(!shared_texture_enabled(true));
    }

    #[test]
    fn opaque_windowed_background_follows_the_resolved_scheme() {
        assert_eq!(
            opaque_windowed_background_color(ColorMode::Light),
            0xFFF0F0F0
        );
        assert_eq!(
            opaque_windowed_background_color(ColorMode::Dark),
            0xFF141414
        );
        assert_eq!(
            opaque_windowed_background_color(ColorMode::System),
            0xFF141414
        );
    }
}
