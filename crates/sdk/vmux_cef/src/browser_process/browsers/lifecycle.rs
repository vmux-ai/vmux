use std::cell::{Cell, RefCell};
use std::rc::Rc;

use bevy_ecs::prelude::Entity;
use bevy_log::{debug, info};
use bevy_math::Vec2;
use cef::{
    Browser, BrowserHost, BrowserSettings, CefString, Client, DictionaryValue, DisplayHandler,
    ImplBrowser, ImplBrowserHost, ImplDictionaryValue, ImplFrame, LoadHandler, RenderHandler,
    RequestContext, WindowInfo, browser_host_create_browser_sync, dictionary_value_create,
};
use raw_window_handle::RawWindowHandle;
use vmux_ecs::channel::ChannelSender;

use crate::browser_process::client_handler::{
    BinDocumentContextHandler, BinEmitEventHandler, BinIpcContext, BinIpcEventRaw,
    ClientHandlerBuilder, ClientMessageHandlers, FocusCanceler, HistorySwipeHandler,
    HistorySwipeRaw, IpcEventRaw, JsEmitEventHandler, SnapshotResultHandler, SnapshotResultRaw,
};
use crate::browser_process::custom_scheme::{RawMediaRequestSender, SchemeRequestSender};
use crate::browser_process::display_handler::{
    ConsoleSenderInner, DisplayHandlerBuilder, SystemCursorIconSenderInner,
    WebviewCefStateSenderInner,
};
use crate::browser_process::life_span_handler::{LifeSpanHandlerBuilder, WebviewPopupSenderInner};
use crate::browser_process::load_handler::{
    WebviewCommittedNavigationSenderInner, WebviewLoadHandlerBuilder,
    WebviewLoadingStateSenderInner,
};
use crate::browser_process::permission_handler::{
    MediaPermissionSenderInner, PermissionHandlerBuilder, revoke_webview_permissions_in,
};
use crate::browser_process::renderer_handler::{
    RenderHandlerBuilder, SharedDeviceScaleFactor, SharedViewSize, TextureWake,
};
use crate::browser_process::request_handler::{
    NetworkSenderInner, RequestHandlerBuilder, WebviewRendererTerminatedSenderInner,
};
use crate::embedded_page::EmbeddedPageEnvConfig;
use crate::platform::active::surface;
use crate::render_process::render_process_handler::{
    BIN_IPC_EPOCH_KEY, BIN_IPC_SURFACE_GENERATION_KEY, INIT_SCRIPT_KEY, INIT_SCRIPT_URL_KEY,
};

use super::context::{
    apply_emulated_color_scheme, ensure_shared_disk_context, ephemeral_request_context,
    register_global_scheme_handlers,
};
use super::devtool_render_handler::DevToolRenderHandlerBuilder;
use super::input::normalize_windowless_frame_rate;
use super::ipc::EvalResultSenderInner;
use super::{Browsers, WebviewBrowser};

const CEF_OSR_BACKGROUND_COLOR_ARGB: u32 = 0xFFFFFFFF;

#[derive(Clone)]
pub struct BrowserSenders {
    pub requester: SchemeRequestSender,
    pub raw_media_requester: RawMediaRequestSender,
    pub ipc_event: ChannelSender<IpcEventRaw>,
    pub bin_ipc_event: ChannelSender<BinIpcEventRaw>,
    pub history_swipe: ChannelSender<HistorySwipeRaw>,
    pub snapshot_result: ChannelSender<SnapshotResultRaw>,
    pub system_cursor_icon: SystemCursorIconSenderInner,
    pub loading_state: WebviewLoadingStateSenderInner,
    pub committed_nav: WebviewCommittedNavigationSenderInner,
    pub cef_state: WebviewCefStateSenderInner,
    pub console: ConsoleSenderInner,
    pub network: NetworkSenderInner,
    pub eval: EvalResultSenderInner,
    pub media_permission: MediaPermissionSenderInner,
    pub popup: WebviewPopupSenderInner,
    pub renderer_terminated: WebviewRendererTerminatedSenderInner,
}

pub struct CreateBrowserParams<'a> {
    pub webview: Entity,
    pub uri: &'a str,
    pub webview_size: Vec2,
    pub device_scale_factor: f32,
    pub senders: BrowserSenders,
    pub texture_wake: Option<TextureWake>,
    pub initialize_scripts: &'a [String],
    pub window_handle: Option<RawWindowHandle>,
    pub disk_profile_root: Option<&'a str>,
    pub accept_language_list: &'a str,
    pub background_color: Option<u32>,
    pub windowless_frame_rate: i32,
    pub windowed: bool,
    pub shared_texture: bool,
    pub native_liquid_glass: bool,
    pub allow_native_focus: bool,
    pub bin_ipc_blocked: bool,
}

pub fn set_control_wake(browsers: &mut Browsers, wake: Option<TextureWake>) {
    browsers.control_wake = wake;
}

pub fn create_browser(browsers: &mut Browsers, params: CreateBrowserParams<'_>) {
    let windowless_frame_rate = normalize_windowless_frame_rate(params.windowless_frame_rate);
    let size = Rc::new(Cell::new(params.webview_size));
    let device_scale = Rc::new(Cell::new(params.device_scale_factor));
    browsers.next_bin_ipc_surface_generation = browsers
        .next_bin_ipc_surface_generation
        .wrapping_add(1)
        .max(1);
    let bin_ipc_context = BinIpcContext::new(
        browsers.next_bin_ipc_surface_generation,
        params.uri,
        params.bin_ipc_blocked,
    );
    let control_wake = effective_control_wake(browsers, params.texture_wake.clone());
    let requester = params.senders.requester.clone();
    let raw_media_requester = params.senders.raw_media_requester.clone();
    let popup_sender = params.senders.popup.clone();
    let eval_sender = params.senders.eval.clone();
    let mut client = build_client_handler(
        browsers,
        params.webview,
        (size.clone(), device_scale.clone()),
        params.senders,
        params.texture_wake.clone(),
        (!params.allow_native_focus, bin_ipc_context.clone()),
    );
    let embedded_config = browsers.embedded_config.borrow().clone();
    register_global_scheme_handlers(
        &embedded_config,
        requester.clone(),
        raw_media_requester.clone(),
        control_wake.clone(),
    );
    let mut ephemeral_local = resolve_ephemeral_or_prepare_shared(
        browsers,
        &embedded_config,
        (
            params.disk_profile_root,
            params.uri,
            params.accept_language_list,
        ),
        (requester, raw_media_requester),
        control_wake,
    );
    let context_for_browser = ephemeral_local
        .as_mut()
        .or(browsers.shared_disk_context.as_mut());
    let window_info = surface::browser_window_info(
        params.window_handle,
        params.webview_size,
        params.windowed,
        params.shared_texture,
    );
    let settings = BrowserSettings {
        windowless_frame_rate,
        background_color: params
            .background_color
            .unwrap_or(CEF_OSR_BACKGROUND_COLOR_ARGB),
        ..Default::default()
    };
    let mut extra = create_extra_info(
        params.initialize_scripts,
        params.uri,
        bin_ipc_context.surface_generation(),
        bin_ipc_context.ipc_epoch(),
    );
    let browser = browser_host_create_browser_sync(
        Some(&window_info),
        Some(&mut client),
        Some(&params.uri.into()),
        Some(&settings),
        extra.as_mut(),
        context_for_browser,
    )
    .expect("Failed to create browser");
    let host = browser.host().expect("Failed to get browser host");
    apply_emulated_color_scheme(&host, browsers.color_scheme);
    let entry = assemble_webview_browser(
        (browser, host, size, device_scale),
        (
            windowless_frame_rate,
            params.windowed,
            params.native_liquid_glass,
            params.allow_native_focus,
        ),
        (
            bin_ipc_context,
            popup_sender,
            eval_sender,
            params.texture_wake,
        ),
    );
    browsers.browsers.insert(params.webview, entry);
}

fn assemble_webview_browser(
    core: (
        Browser,
        BrowserHost,
        SharedViewSize,
        SharedDeviceScaleFactor,
    ),
    flags: (i32, bool, bool, bool),
    hooks: (
        BinIpcContext,
        WebviewPopupSenderInner,
        EvalResultSenderInner,
        Option<TextureWake>,
    ),
) -> WebviewBrowser {
    let (client, host, size, device_scale) = core;
    let (windowless_frame_rate, windowed, native_liquid_glass, allow_native_focus) = flags;
    let (bin_ipc_context, webview_popup_sender, eval_tx, texture_wake) = hooks;
    if !windowed {
        host.was_hidden(0);
    }
    let platform = surface::init_surface_state(&host, windowed, native_liquid_glass);
    WebviewBrowser {
        client,
        host,
        size,
        device_scale,
        windowless_frame_rate: Cell::new(windowless_frame_rate),
        hidden: Cell::new(windowed),
        last_mouse_move: Cell::new(None),
        last_renderer_focus: Cell::new(None),
        windowed,
        bin_ipc_context,
        allow_native_focus,
        webview_popup_sender,
        eval_tx,
        devtools_observer: RefCell::new(None),
        texture_wake,
        platform,
    }
}

fn resolve_ephemeral_or_prepare_shared(
    browsers: &mut Browsers,
    embedded_config: &EmbeddedPageEnvConfig,
    profile: (Option<&str>, &str, &str),
    requesters: (SchemeRequestSender, RawMediaRequestSender),
    control_wake: Option<TextureWake>,
) -> Option<RequestContext> {
    let (disk_profile_root, uri, accept_language_list) = profile;
    let (requester, raw_media_requester) = requesters;
    match disk_profile_root
        .filter(|root| !root.trim().is_empty())
        .filter(|_| !embedded_config.requires_extension_free_context(uri))
    {
        Some(root) => {
            ensure_shared_disk_context(
                browsers,
                embedded_config,
                requester,
                raw_media_requester,
                root,
                accept_language_list,
                control_wake,
            );
            None
        }
        None => ephemeral_request_context(
            embedded_config,
            requester,
            raw_media_requester,
            accept_language_list,
            control_wake,
        ),
    }
}

pub fn close_browser(browsers: &mut Browsers, webview: &Entity) {
    revoke_webview_permissions_in(&browsers.permissions, *webview);
    if let Some(browser) = browsers.browsers.remove(webview) {
        browser.host.close_dev_tools();
        surface::cleanup_surface(&browser.host, &browser.platform, browser.windowed);
        browser.host.close_browser(true as _);
        debug!("Closed browser with webview: {:?}", webview);
    }
}

pub fn close_all_browsers(browsers: &mut Browsers) -> Vec<Entity> {
    let entities: Vec<Entity> = browsers.browsers.keys().copied().collect();
    for entity in &entities {
        close_browser(browsers, entity);
    }
    entities
}

pub fn commit_navigation(
    browsers: &Browsers,
    webview: &Entity,
    url: &str,
    navigation_epoch: Option<u64>,
) -> Option<(u64, u64)> {
    let context = &browsers.browsers.get(webview)?.bin_ipc_context;
    if navigation_epoch.is_some_and(|epoch| epoch != context.navigation_epoch()) {
        return None;
    }
    Some((context.surface_generation(), context.commit(url)))
}

pub fn show_devtool(browsers: &Browsers, webview: &Entity) {
    let Some(browser) = browsers.browsers.get(webview) else {
        return;
    };
    browser.host.show_dev_tools(
        Some(&WindowInfo::default()),
        Some(
            &mut ClientHandlerBuilder::new(
                RenderHandler::new(DevToolRenderHandlerBuilder::default()),
                Rc::clone(&browsers.embedded_config),
            )
            .with_life_span_handler(LifeSpanHandlerBuilder::build(
                *webview,
                browser.webview_popup_sender.clone(),
                browsers.permissions.clone(),
                browser.texture_wake.clone(),
            ))
            .build(),
        ),
        Some(&BrowserSettings::default()),
        None,
    );
}

pub fn close_devtools(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        browser.host.close_dev_tools();
    }
}

pub fn go_back(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64)> {
    let browser = browsers.browsers.get(webview)?;
    if browser.client.can_go_back() != 1 {
        return None;
    }
    let revision = browser.bin_ipc_context.history();
    browser.client.go_back();
    Some((browser.bin_ipc_context.surface_generation(), revision))
}

pub fn go_forward(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64)> {
    let browser = browsers.browsers.get(webview)?;
    if browser.client.can_go_forward() != 1 {
        return None;
    }
    let revision = browser.bin_ipc_context.history();
    browser.client.go_forward();
    Some((browser.bin_ipc_context.surface_generation(), revision))
}

pub fn navigate(browsers: &Browsers, webview: &Entity, url: &str) -> Option<(u64, u64)> {
    let browser = browsers.browsers.get(webview)?;
    let frame = browser.client.main_frame()?;
    let revision = browser.bin_ipc_context.navigate(url);
    frame.load_url(Some(&url.into()));
    Some((browser.bin_ipc_context.surface_generation(), revision))
}

pub fn reload_webview(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64)> {
    let browser = browsers.browsers.get(webview)?;
    let revision = browser.bin_ipc_context.reload();
    browser.client.reload();
    Some((browser.bin_ipc_context.surface_generation(), revision))
}

pub fn stop_loading_webview(browsers: &Browsers, webview: &Entity) {
    if let Some(browser) = browsers.browsers.get(webview) {
        browser.client.stop_load();
    }
}

pub fn reload_webview_ignore_cache(browsers: &Browsers, webview: &Entity) -> Option<(u64, u64)> {
    let browser = browsers.browsers.get(webview)?;
    let revision = browser.bin_ipc_context.reload();
    browser.client.reload_ignore_cache();
    Some((browser.bin_ipc_context.surface_generation(), revision))
}

pub fn zoom_level(browsers: &Browsers, webview: &Entity) -> Option<f64> {
    browsers
        .browsers
        .get(webview)
        .map(|browser| browser.host.zoom_level())
}

pub fn set_zoom_level(browsers: &Browsers, webview: &Entity, zoom_level: f64) {
    if let Some(browser) = browsers.browsers.get(webview) {
        browser.host.set_zoom_level(zoom_level);
    }
}

pub fn set_audio_muted(browsers: &Browsers, webview: &Entity, muted: bool) {
    if let Some(browser) = browsers.browsers.get(webview) {
        browser.host.set_audio_muted(muted as _);
    }
}

pub fn reload_all(browsers: &Browsers) {
    for browser in browsers.browsers.values() {
        info!("Reloading browser");
        browser.client.reload();
    }
}

fn effective_control_wake(
    browsers: &Browsers,
    fallback: Option<TextureWake>,
) -> Option<TextureWake> {
    browsers.control_wake.clone().or(fallback)
}

fn build_client_handler(
    browsers: &Browsers,
    webview: Entity,
    geometry: (SharedViewSize, SharedDeviceScaleFactor),
    senders: BrowserSenders,
    texture_wake: Option<TextureWake>,
    options: (bool, BinIpcContext),
) -> Client {
    let (size, device_scale) = geometry;
    let (cancel_native_focus, bin_ipc_context) = options;
    let control_wake = effective_control_wake(browsers, texture_wake.clone());
    let client = ClientHandlerBuilder::new(
        RenderHandler::new(RenderHandlerBuilder::from((
            webview,
            texture_wake,
            size,
            device_scale,
        ))),
        Rc::clone(&browsers.embedded_config),
    )
    .with_wake(control_wake.clone());
    let client = if cancel_native_focus {
        client.with_focus_handler(FocusCanceler::build(control_wake.clone()))
    } else {
        client
    };
    let handlers = ClientMessageHandlers {
        js_emit: Some(JsEmitEventHandler::new(
            webview,
            senders.ipc_event,
            Rc::clone(&browsers.embedded_config),
        )),
        history_swipe: Some(HistorySwipeHandler::new(webview, senders.history_swipe)),
        bin_emit: Some(BinEmitEventHandler::new(
            webview,
            senders.bin_ipc_event,
            bin_ipc_context.clone(),
        )),
        bin_document: Some(BinDocumentContextHandler::new(bin_ipc_context.clone())),
        snapshot_result: Some(SnapshotResultHandler::new(webview, senders.snapshot_result)),
    };
    client
        .with_display_handler(DisplayHandler::new(DisplayHandlerBuilder::from((
            webview,
            senders.system_cursor_icon,
            senders.cef_state,
            senders.console,
            control_wake.clone(),
        ))))
        .with_load_handler(LoadHandler::new(WebviewLoadHandlerBuilder::from((
            webview,
            senders.loading_state,
            senders.committed_nav,
            bin_ipc_context,
            control_wake.clone(),
        ))))
        .with_life_span_handler(LifeSpanHandlerBuilder::build(
            webview,
            senders.popup.clone(),
            browsers.permissions.clone(),
            control_wake.clone(),
        ))
        .with_request_handler(RequestHandlerBuilder::build(
            webview,
            senders.popup,
            senders.renderer_terminated,
            senders.network,
            Rc::clone(&browsers.embedded_config),
            control_wake.clone(),
        ))
        .with_permission_handler(PermissionHandlerBuilder::build(
            webview,
            senders.media_permission,
            browsers.permissions.clone(),
            control_wake,
        ))
        .with_message_handlers(handlers)
        .build()
}

fn create_extra_info(
    scripts: &[String],
    uri: &str,
    surface_generation: u64,
    ipc_epoch: u64,
) -> Option<DictionaryValue> {
    let extra = dictionary_value_create()?;
    if !scripts.is_empty() {
        extra.set_string(
            Some(&CefString::from(INIT_SCRIPT_KEY)),
            Some(&CefString::from(scripts.join(";").as_str())),
        );
        extra.set_string(
            Some(&CefString::from(INIT_SCRIPT_URL_KEY)),
            Some(&CefString::from(uri)),
        );
    }
    extra.set_string(
        Some(&CefString::from(BIN_IPC_SURFACE_GENERATION_KEY)),
        Some(&CefString::from(surface_generation.to_string().as_str())),
    );
    extra.set_string(
        Some(&CefString::from(BIN_IPC_EPOCH_KEY)),
        Some(&CefString::from(ipc_epoch.to_string().as_str())),
    );
    Some(extra)
}
