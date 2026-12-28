use bevy_app::{App, AppExit, Last, Plugin, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::{
    Changed, Commands, Entity, IntoScheduleConfigs, NonSend, NonSendMut, Query, Res, With,
};
use bevy_ecs::schedule::common_conditions::{on_message, resource_changed};
use bevy_window::{CursorIcon, Window};
use vmux_channel::ChannelSender;

use crate::CefOsCryptKeyProvider;
use crate::browser_process::browser_process_handler::EmbeddedConfigSync;
use crate::browser_process::browsers::{
    set_accept_language_list, set_audio_muted, set_color_scheme, set_zoom_level,
    update_browsers_embedded_config,
};
use crate::browser_process::permission_handler::{
    PendingMediaPermissions, expire_pending_permissions_in, revoke_all_permissions_in,
};
use crate::cef_state::{
    CefConsoleReceiver, CefConsoleSender, CefEvalResultReceiver, CefEvalResultSender,
    CefNetworkReceiver, CefNetworkSender, MediaPermissionReceiver, MediaPermissionSender,
    WebviewCefStateReceiver, WebviewCefStateSender,
};
use crate::common::{
    AudioMuted, CefSuppressPointerInput, CustomSchemePlugin, HistorySwipeVisualOffset, HostWindow,
    MessageLoopPlugin, PreloadScripts, WebviewMaxFrameRate, WebviewNativeLiquidGlass,
    WebviewNativeOverlay, WebviewOpaqueWindowedBackground, WebviewSize, WebviewSource,
    WebviewWindowed, WebviewWindowedNativeFocus, ZoomLevel,
};
use crate::core::prelude::{
    Browsers, CefAcceptLanguageList, CefColorScheme, CefDiskProfileEnvConfig, CefEmbeddedHosts,
    CefEmbeddedPageEnvConfig, CefExtensions, CefSchemeRoute, CommandLineConfig,
    compile_time_cef_embedded_scheme,
};
use crate::cursor_icon::{SystemCursorIconReceiver, SystemCursorIconSender};
use crate::loading_state::{
    WebviewCommittedNavigationReceiver, WebviewCommittedNavigationSender,
    WebviewLoadingStateReceiver, WebviewLoadingStateSender,
};
use crate::navigation::NavigationPlugin;
use crate::popup_state::{WebviewPopupReceiver, WebviewPopupSender};
use crate::prelude::{CefSystems, IpcPlugin, WebviewPlugin};
use crate::renderer_state::{WebviewRendererTerminatedReceiver, WebviewRendererTerminatedSender};

#[derive(Debug, Clone)]
pub struct CefPlugin {
    pub command_line_config: CommandLineConfig,
    pub extensions: CefExtensions,
    pub root_cache_path: Option<String>,
    pub locale: String,
    pub accept_language_list: String,
    pub embedded_scheme: String,
    pub embedded_hosts: CefEmbeddedHosts,
    pub scheme_routes: Vec<CefSchemeRoute>,
    pub bridge_origins: Vec<String>,
    pub os_crypt_key_provider: Option<CefOsCryptKeyProvider>,
}

impl Default for CefPlugin {
    fn default() -> Self {
        Self {
            command_line_config: CommandLineConfig::default(),
            extensions: CefExtensions::default(),
            root_cache_path: None,
            locale: "en-US".to_string(),
            accept_language_list: "en-US,en;q=0.9".to_string(),
            embedded_scheme: compile_time_cef_embedded_scheme().to_string(),
            embedded_hosts: CefEmbeddedHosts::default(),
            scheme_routes: Vec::new(),
            bridge_origins: Vec::new(),
            os_crypt_key_provider: None,
        }
    }
}

impl Plugin for CefPlugin {
    fn build(&self, app: &mut App) {
        let embedded_config = CefEmbeddedPageEnvConfig::new(
            self.embedded_scheme.clone(),
            self.embedded_hosts.clone(),
        )
        .with_scheme_routes(self.scheme_routes.clone())
        .with_bridge_origins(self.bridge_origins.clone());
        let (embedded_config_tx, embedded_config_sync) =
            EmbeddedConfigSync::pair(embedded_config.clone());
        let (cursor_tx, cursor_rx) = ChannelSender::unbounded();
        let (loading_tx, loading_rx) = ChannelSender::unbounded();
        let (nav_tx, nav_rx) = ChannelSender::unbounded();
        let (state_tx, state_rx) = ChannelSender::unbounded();
        let (console_tx, console_rx) = ChannelSender::unbounded();
        let (network_tx, network_rx) = ChannelSender::unbounded();
        let (eval_tx, eval_rx) = ChannelSender::unbounded();
        let (media_tx, media_rx) = ChannelSender::unbounded();
        let (popup_tx, popup_rx) = ChannelSender::unbounded();
        let (renderer_tx, renderer_rx) = ChannelSender::unbounded();
        app.insert_resource(embedded_config.clone())
            .insert_non_send(embedded_config_tx)
            .insert_non_send(PendingMediaPermissions::default())
            .insert_resource(CefDiskProfileEnvConfig(self.root_cache_path.clone()))
            .insert_resource(SystemCursorIconSender(cursor_tx))
            .insert_resource(SystemCursorIconReceiver(cursor_rx.0))
            .insert_resource(WebviewLoadingStateSender(loading_tx))
            .insert_resource(WebviewLoadingStateReceiver(loading_rx.0))
            .insert_resource(WebviewCommittedNavigationSender(nav_tx))
            .insert_resource(WebviewCommittedNavigationReceiver(nav_rx.0))
            .insert_resource(WebviewCefStateSender(state_tx))
            .insert_resource(WebviewCefStateReceiver(state_rx.0))
            .insert_resource(CefConsoleSender(console_tx))
            .insert_resource(CefConsoleReceiver(console_rx.0))
            .insert_resource(CefNetworkSender(network_tx))
            .insert_resource(CefNetworkReceiver(network_rx.0))
            .insert_resource(CefEvalResultSender(eval_tx))
            .insert_resource(CefEvalResultReceiver(eval_rx.0))
            .insert_resource(MediaPermissionSender(media_tx))
            .insert_resource(MediaPermissionReceiver(media_rx.0))
            .insert_resource(WebviewPopupSender(popup_tx))
            .insert_resource(WebviewPopupReceiver(popup_rx.0))
            .insert_resource(WebviewRendererTerminatedSender(renderer_tx))
            .insert_resource(WebviewRendererTerminatedReceiver(renderer_rx.0))
            .register_type::<WebviewSize>()
            .register_type::<WebviewSource>()
            .register_type::<WebviewWindowed>()
            .register_type::<WebviewNativeLiquidGlass>()
            .register_type::<WebviewOpaqueWindowedBackground>()
            .register_type::<WebviewWindowedNativeFocus>()
            .register_type::<WebviewMaxFrameRate>()
            .register_type::<WebviewNativeOverlay>()
            .register_type::<HistorySwipeVisualOffset>()
            .register_type::<HostWindow>()
            .register_type::<ZoomLevel>()
            .register_type::<AudioMuted>()
            .register_type::<PreloadScripts>()
            .add_plugins((
                CustomSchemePlugin,
                MessageLoopPlugin {
                    config: self.command_line_config.clone(),
                    extensions: self.extensions.clone(),
                    root_cache_path: self.root_cache_path.clone(),
                    locale: self.locale.clone(),
                    accept_language_list: self.accept_language_list.clone(),
                    os_crypt_key_provider: self.os_crypt_key_provider,
                    embedded_page_config: embedded_config,
                    embedded_config_sync,
                },
                WebviewPlugin,
                IpcPlugin,
                NavigationPlugin,
            ))
            .add_systems(
                Update,
                (
                    sync_color_scheme.before(CefSystems::CreateAndResize),
                    sync_accept_language.before(CefSystems::CreateAndResize),
                    sync_embedded_page_config
                        .before(CefSystems::CreateAndResize)
                        .run_if(resource_changed::<CefEmbeddedPageEnvConfig>),
                    expire_media_permissions,
                    update_cursor_icon,
                    sync_zoom.run_if(any_changed_zoom),
                    sync_audio_mute.run_if(any_changed_audio_mute),
                ),
            )
            .add_systems(
                Last,
                revoke_permissions_on_exit
                    .before(CefSystems::Shutdown)
                    .run_if(on_message::<AppExit>),
            );
        app.world_mut().spawn(CefSuppressPointerInput::default());
        app.world_mut().spawn((
            CefAcceptLanguageList(self.accept_language_list.clone()),
            CefColorScheme::default(),
        ));
    }
}

fn expire_media_permissions(permissions: NonSend<PendingMediaPermissions>) {
    expire_pending_permissions_in(&permissions);
}

fn revoke_permissions_on_exit(
    mut exits: MessageReader<AppExit>,
    permissions: NonSend<PendingMediaPermissions>,
) {
    if exits.read().next().is_some() {
        revoke_all_permissions_in(&permissions);
    }
}

fn sync_color_scheme(
    mut browsers: NonSendMut<Browsers>,
    schemes: Query<&CefColorScheme, Changed<CefColorScheme>>,
) {
    if let Some(scheme) = schemes.iter().next() {
        set_color_scheme(&mut browsers, scheme.0);
    }
}

fn sync_accept_language(
    mut browsers: NonSendMut<Browsers>,
    languages: Query<&CefAcceptLanguageList, Changed<CefAcceptLanguageList>>,
) {
    if let Some(language) = languages.iter().next() {
        set_accept_language_list(&mut browsers, &language.0);
    }
}

fn sync_embedded_page_config(
    browsers: NonSend<Browsers>,
    sync_tx: NonSend<ChannelSender<CefEmbeddedPageEnvConfig>>,
    config: Res<CefEmbeddedPageEnvConfig>,
) {
    update_browsers_embedded_config(&browsers, config.clone());
    let _ = sync_tx.send(config.clone());
}

fn update_cursor_icon(
    mut commands: Commands,
    cursor_icon_receiver: Res<SystemCursorIconReceiver>,
    windows: Query<Entity, With<Window>>,
) {
    while let Some(cursor_icon) = cursor_icon_receiver.0.try_recv() {
        for window in windows.iter() {
            commands
                .entity(window)
                .try_insert(CursorIcon::System(cursor_icon));
        }
    }
}

fn any_changed_zoom(zoom: Query<&ZoomLevel, Changed<ZoomLevel>>) -> bool {
    !zoom.is_empty()
}

fn sync_zoom(browsers: NonSend<Browsers>, zoom: Query<(Entity, &ZoomLevel), Changed<ZoomLevel>>) {
    for (entity, zoom_level) in zoom.iter() {
        set_zoom_level(&browsers, &entity, zoom_level.0);
    }
}

fn any_changed_audio_mute(audio_mute: Query<&AudioMuted, Changed<AudioMuted>>) -> bool {
    !audio_mute.is_empty()
}

fn sync_audio_mute(
    browsers: NonSend<Browsers>,
    audio_mute: Query<(Entity, &AudioMuted), Changed<AudioMuted>>,
) {
    for (entity, mute) in audio_mute.iter() {
        set_audio_muted(&browsers, &entity, mute.0);
    }
}
