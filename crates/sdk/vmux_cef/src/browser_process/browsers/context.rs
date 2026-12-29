use std::sync::Once;

use bevy_log::warn;
use cef::{
    BrowserHost, CefString, ImplBrowserHost, ImplDictionaryValue, ImplListValue,
    ImplPreferenceManager, ImplRequestContext, ImplValue, RequestContext, RequestContextHandler,
    RequestContextSettings, SchemeHandlerFactory, dictionary_value_create, list_value_create,
    register_scheme_handler_factory, value_create,
};

use crate::browser_process::custom_scheme::{
    LocalSchemaHandlerBuilder, RawMediaRequestSender, SchemeRequestSender,
};
use crate::browser_process::renderer_handler::TextureWake;
use crate::browser_process::request_context_handler::RequestContextHandlerBuilder;
use crate::embedded_page::{EmbeddedPageEnvConfig, compile_time_cef_embedded_scheme};

use super::{Browsers, ColorMode};

static REGISTER_GLOBAL_SCHEME_HANDLER_FACTORIES: Once = Once::new();

pub fn release_shared_context(browsers: &mut Browsers) {
    browsers.shared_disk_context = None;
}

pub fn set_accept_language_list(browsers: &mut Browsers, accept_language_list: &str) {
    if accept_language_list.trim().is_empty() {
        return;
    }
    if let Some(context) = browsers.shared_disk_context.as_ref() {
        set_accept_language_preference(context, accept_language_list);
    }
    for browser in browsers.browsers.values() {
        if let Some(context) = browser.host.request_context() {
            set_accept_language_preference(&context, accept_language_list);
        }
    }
}

pub fn set_color_scheme(browsers: &mut Browsers, mode: ColorMode) {
    browsers.color_scheme = mode;
    for browser in browsers.browsers.values() {
        apply_emulated_color_scheme(&browser.host, mode);
    }
}

pub(super) fn register_global_scheme_handlers(
    cfg: &EmbeddedPageEnvConfig,
    requester: SchemeRequestSender,
    raw_media_requester: RawMediaRequestSender,
    wake: Option<TextureWake>,
) {
    let cfg = cfg.clone();
    REGISTER_GLOBAL_SCHEME_HANDLER_FACTORIES.call_once(move || {
        let ct = compile_time_cef_embedded_scheme();
        if cfg.scheme != ct {
            warn!(
                "vmux_cef: runtime embedded scheme {:?} != build-time scheme {:?}",
                cfg.scheme.as_str(),
                ct
            );
        }
        let mut embedded_factory =
            SchemeHandlerFactory::from(LocalSchemaHandlerBuilder::from((
                requester.clone(),
                raw_media_requester.clone(),
                wake.clone(),
            )));
        let ok_embedded = register_scheme_handler_factory(
            Some(&cfg.scheme.as_str().into()),
            None,
            Some(&mut embedded_factory),
        );
        assert_eq!(
            ok_embedded, 1,
            "cef_register_scheme_handler_factory(embedded page scheme) failed with code {ok_embedded}"
        );
        for route in &cfg.scheme_routes {
            if !route.register_handler {
                continue;
            }
            let mut route_factory = SchemeHandlerFactory::from(LocalSchemaHandlerBuilder::from((
                requester.clone(),
                raw_media_requester.clone(),
                wake.clone(),
            )));
            let ok_route = register_scheme_handler_factory(
                Some(&route.scheme.as_str().into()),
                None,
                Some(&mut route_factory),
            );
            assert_eq!(
                ok_route, 1,
                "cef_register_scheme_handler_factory({}) failed with code {ok_route}",
                route.scheme
            );
        }
    });
}

pub(super) fn ensure_shared_disk_context(
    browsers: &mut Browsers,
    cfg: &EmbeddedPageEnvConfig,
    requester: SchemeRequestSender,
    raw_media_requester: RawMediaRequestSender,
    root: &str,
    accept_language_list: &str,
    wake: Option<TextureWake>,
) {
    if browsers.shared_disk_context.is_some() {
        return;
    }
    let settings = RequestContextSettings {
        cache_path: root.into(),
        persist_session_cookies: 1,
        accept_language_list: accept_language_list.into(),
        ..Default::default()
    };
    let mut context = cef::request_context_create_context(
        Some(&settings),
        Some(&mut RequestContextHandler::from(
            RequestContextHandlerBuilder::default(),
        )),
    );
    if let Some(context) = context.as_mut() {
        register_context_scheme_handlers(context, cfg, requester, raw_media_requester, wake);
    }
    browsers.shared_disk_context = context;
}

pub(super) fn ephemeral_request_context(
    cfg: &EmbeddedPageEnvConfig,
    requester: SchemeRequestSender,
    raw_media_requester: RawMediaRequestSender,
    accept_language_list: &str,
    wake: Option<TextureWake>,
) -> Option<RequestContext> {
    let settings = RequestContextSettings {
        accept_language_list: accept_language_list.into(),
        ..Default::default()
    };
    let mut context = cef::request_context_create_context(
        Some(&settings),
        Some(&mut RequestContextHandler::from(
            RequestContextHandlerBuilder::default(),
        )),
    );
    if let Some(context) = context.as_mut() {
        register_context_scheme_handlers(context, cfg, requester, raw_media_requester, wake);
    }
    context
}

pub(super) fn apply_emulated_color_scheme(host: &BrowserHost, mode: ColorMode) {
    let Some(mut params) = dictionary_value_create() else {
        return;
    };
    let Some(mut features) = list_value_create() else {
        return;
    };
    let value = match mode {
        ColorMode::Light => Some("light"),
        ColorMode::Dark => Some("dark"),
        ColorMode::System => None,
    };
    if let Some(value) = value
        && let Some(mut feature) = dictionary_value_create()
    {
        feature.set_string(Some(&"name".into()), Some(&"prefers-color-scheme".into()));
        feature.set_string(Some(&"value".into()), Some(&value.into()));
        features.set_dictionary(0, Some(&mut feature));
    }
    params.set_list(Some(&"features".into()), Some(&mut features));
    host.execute_dev_tools_method(
        0,
        Some(&"Emulation.setEmulatedMedia".into()),
        Some(&mut params),
    );
}

fn register_context_scheme_handlers(
    context: &mut RequestContext,
    cfg: &EmbeddedPageEnvConfig,
    requester: SchemeRequestSender,
    raw_media_requester: RawMediaRequestSender,
    wake: Option<TextureWake>,
) {
    context.register_scheme_handler_factory(
        Some(&cfg.scheme.as_str().into()),
        None,
        Some(&mut SchemeHandlerFactory::from(
            LocalSchemaHandlerBuilder::from((
                requester.clone(),
                raw_media_requester.clone(),
                wake.clone(),
            )),
        )),
    );
    for route in &cfg.scheme_routes {
        if !route.register_handler {
            continue;
        }
        context.register_scheme_handler_factory(
            Some(&route.scheme.as_str().into()),
            None,
            Some(&mut SchemeHandlerFactory::from(
                LocalSchemaHandlerBuilder::from((
                    requester.clone(),
                    raw_media_requester.clone(),
                    wake.clone(),
                )),
            )),
        );
    }
}

fn set_accept_language_preference(context: &RequestContext, accept_language_list: &str) {
    let name: CefString = "intl.accept_languages".into();
    if context.can_set_preference(Some(&name)) == 0 {
        return;
    }
    let Some(mut value) = value_create() else {
        return;
    };
    if value.set_string(Some(&accept_language_list.into())) == 0 {
        return;
    }
    let mut error = CefString::default();
    if context.set_preference(Some(&name), Some(&mut value), Some(&mut error)) == 0 {
        warn!("failed to set CEF accept-language preference");
    }
}
