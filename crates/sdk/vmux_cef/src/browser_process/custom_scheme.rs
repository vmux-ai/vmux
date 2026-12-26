use std::cell::RefCell;
use std::mem;
use std::ops::Deref;
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::ptr;
use std::rc::Rc as StdRc;

use bevy_asset::Asset;
use bevy_ecs::prelude::{Component, Resource};
use bevy_reflect::{Reflect, ReflectDeserialize, ReflectSerialize};
use bevy_tasks::IoTaskPool;
use cef::rc::{Rc, RcImpl};
use cef::{
    Browser, Callback, CefString, Frame, ImplCallback, ImplRequest, ImplResourceHandler,
    ImplResponse, ImplSchemeHandlerFactory, Request, ResourceHandler, ResourceReadCallback,
    Response, SchemeHandlerFactory, WrapResourceHandler, WrapSchemeHandlerFactory, sys,
};
use cef_dll_sys::{_cef_resource_handler_t, cef_base_ref_counted_t};
use serde::{Deserialize, Serialize};
use vmux_channel::{ChannelReceiver, ChannelSender};

use crate::browser_process::renderer_handler::TextureWake;
use crate::embedded_page::CefEmbeddedPageEnvConfig;
use crate::media_raw::{RawMediaResponse, raw_media_request};
use crate::v8::cef_string_into_string;
use data_responser::{DataResponser, parse_bytes_single_range};
use headers_responser::HeadersResponser;

mod data_responser;
mod headers_responser;

fn split_custom_scheme_host_and_tail(path_part: &str) -> Option<(&str, &str)> {
    let s = path_part.trim_start_matches('/');
    if s.is_empty() {
        return None;
    }
    match s.split_once('/') {
        Some((host, tail)) => {
            let host = host.trim();
            let tail = tail.trim_matches('/');
            if host.is_empty() {
                None
            } else {
                Some((host, tail))
            }
        }
        None => Some((s.trim(), "")),
    }
}

fn tail_has_extension(tail: &str) -> bool {
    tail.rsplit('/').next().is_some_and(|seg| seg.contains('.'))
}

fn normalize_url_path_tail(path: &str) -> String {
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

pub fn asset_load_path_from_request_url_with(url: &str, cfg: &CefEmbeddedPageEnvConfig) -> String {
    const EMBEDDED_SCHEME: &str = "embedded://";

    for route in &cfg.scheme_routes {
        let prefix = route.scheme_prefix();
        if let Some(after) = url.strip_prefix(&prefix) {
            let after = if route.strip_self_host {
                if after == route.host {
                    ""
                } else if let Some(rest) = after.strip_prefix(&route.host) {
                    if rest.starts_with('/') { rest } else { after }
                } else {
                    after
                }
            } else {
                after
            };
            let path = after.split(['?', '#']).next().unwrap_or(after);
            let normalized = normalize_url_path_tail(path.trim_start_matches('/'));
            if normalized.starts_with("wasm/") || normalized.starts_with("assets/") {
                return format!("{EMBEDDED_SCHEME}{}/{normalized}", route.host);
            }
            return format!("{EMBEDDED_SCHEME}{}", route.default_document);
        }
    }

    if let Some(rest) = url.strip_prefix(cfg.scheme_prefix()) {
        let path_part = rest.split(['?', '#']).next().unwrap_or(rest);
        let Some((host, tail)) = split_custom_scheme_host_and_tail(path_part) else {
            return String::new();
        };
        let tail = normalize_url_path_tail(tail);
        if let Some(entry) = cfg.hosts.entry_for_host(host) {
            if tail.is_empty() || !tail_has_extension(&tail) {
                format!("{EMBEDDED_SCHEME}{}", entry.default_document)
            } else {
                let rel = Path::new(entry.default_document.as_str())
                    .parent()
                    .and_then(|p| p.to_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != ".")
                    .map(|base| base.trim_matches(['/', '\\']))
                    .filter(|s| !s.is_empty());
                match rel {
                    Some(base) => format!("{EMBEDDED_SCHEME}{base}/{tail}"),
                    None => format!("{EMBEDDED_SCHEME}{tail}"),
                }
            }
        } else {
            let full =
                normalize_url_path_tail(path_part.trim_start_matches('/').trim_end_matches('/'));
            if full.is_empty() {
                String::new()
            } else {
                format!("{EMBEDDED_SCHEME}{full}")
            }
        }
    } else {
        String::new()
    }
}

#[derive(Asset, Reflect, Debug, Clone, Serialize, Deserialize)]
#[reflect(Debug, Serialize, Deserialize)]
pub struct CefResponse {
    pub mime_type: String,
    pub status_code: u32,
    pub data: Vec<u8>,
}

impl Default for CefResponse {
    fn default() -> Self {
        Self {
            mime_type: "text/html".to_string(),
            status_code: 404,
            data: b"<!DOCTYPE html><html><body><h1>404 Not Found</h1></body></html>".to_vec(),
        }
    }
}

#[derive(Debug, Clone, Component)]
pub struct Responser(pub ChannelSender<CefResponse>);

#[derive(Resource, Debug, Clone)]
pub struct CefRequestSender(pub ChannelSender<CefRequest>);

impl Deref for CefRequestSender {
    type Target = ChannelSender<CefRequest>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Debug)]
pub struct CefRequestReceiver(pub ChannelReceiver<CefRequest>);

#[derive(Debug, Clone)]
pub struct CefRequest {
    pub uri: String,
    pub url: String,
    pub responser: Responser,
}

pub struct RawMediaRequest {
    pub path: PathBuf,
    pub reply: ChannelSender<RawMediaResponse>,
}

#[derive(Resource, Debug, Clone)]
pub struct RawMediaRequestSender(pub ChannelSender<RawMediaRequest>);

#[derive(Resource, Debug)]
pub struct RawMediaRequestReceiver(pub ChannelReceiver<RawMediaRequest>);

pub struct LocalSchemaHandlerBuilder {
    object: *mut RcImpl<sys::_cef_scheme_handler_factory_t, Self>,
    requester: CefRequestSender,
    raw_media_requester: RawMediaRequestSender,
    wake: Option<TextureWake>,
}

impl LocalSchemaHandlerBuilder {
    pub fn build(
        requester: CefRequestSender,
        raw_media_requester: RawMediaRequestSender,
        wake: Option<TextureWake>,
    ) -> SchemeHandlerFactory {
        SchemeHandlerFactory::new(Self {
            object: ptr::null_mut(),
            requester,
            raw_media_requester,
            wake,
        })
    }
}

impl Rc for LocalSchemaHandlerBuilder {
    fn as_base(&self) -> &sys::cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl WrapSchemeHandlerFactory for LocalSchemaHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_scheme_handler_factory_t, Self>) {
        self.object = object;
    }
}

impl Clone for LocalSchemaHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            requester: self.requester.clone(),
            raw_media_requester: self.raw_media_requester.clone(),
            wake: self.wake.clone(),
        }
    }
}

impl ImplSchemeHandlerFactory for LocalSchemaHandlerBuilder {
    fn create(
        &self,
        _browser: Option<&mut Browser>,
        _frame: Option<&mut Frame>,
        _scheme_name: Option<&CefString>,
        _request: Option<&mut Request>,
    ) -> Option<ResourceHandler> {
        Some(LocalResourceHandlerBuilder::build(
            self.requester.clone(),
            self.raw_media_requester.clone(),
            self.wake.clone(),
        ))
    }

    #[inline]
    fn get_raw(&self) -> *mut sys::_cef_scheme_handler_factory_t {
        self.object.cast()
    }
}

struct PreparedSchemeResponse {
    headers: HeadersResponser,
    data: DataResponser,
}

#[derive(Default)]
struct LocalResourceState {
    pending: Option<ChannelReceiver<PreparedSchemeResponse>>,
    ready: Option<PreparedSchemeResponse>,
}

struct LocalResourceHandlerBuilder {
    object: *mut RcImpl<_cef_resource_handler_t, Self>,
    requester: CefRequestSender,
    raw_media_requester: RawMediaRequestSender,
    wake: Option<TextureWake>,
    state: StdRc<RefCell<LocalResourceState>>,
}

impl LocalResourceHandlerBuilder {
    fn build(
        requester: CefRequestSender,
        raw_media_requester: RawMediaRequestSender,
        wake: Option<TextureWake>,
    ) -> ResourceHandler {
        ResourceHandler::new(Self {
            object: ptr::null_mut(),
            requester,
            raw_media_requester,
            wake,
            state: StdRc::new(RefCell::new(LocalResourceState::default())),
        })
    }
}

impl WrapResourceHandler for LocalResourceHandlerBuilder {
    fn wrap_rc(&mut self, object: *mut RcImpl<sys::_cef_resource_handler_t, Self>) {
        self.object = object;
    }
}

impl Clone for LocalResourceHandlerBuilder {
    fn clone(&self) -> Self {
        let object = unsafe {
            let rc_impl = &mut *self.object;
            rc_impl.interface.add_ref();
            rc_impl
        };
        Self {
            object,
            requester: self.requester.clone(),
            raw_media_requester: self.raw_media_requester.clone(),
            wake: self.wake.clone(),
            state: StdRc::clone(&self.state),
        }
    }
}

impl Rc for LocalResourceHandlerBuilder {
    fn as_base(&self) -> &cef_base_ref_counted_t {
        unsafe {
            let base = &*self.object;
            mem::transmute(&base.cef_object)
        }
    }
}

impl ImplResourceHandler for LocalResourceHandlerBuilder {
    fn open(
        &self,
        request: Option<&mut Request>,
        handle_request: Option<&mut c_int>,
        callback: Option<&mut Callback>,
    ) -> c_int {
        let Some(request) = request else {
            return 0;
        };
        let range_header_value =
            cef_string_into_string(request.header_by_name(Some(&"Range".into())));
        let range = parse_bytes_single_range(&range_header_value);
        let Some(callback) = callback.cloned() else {
            return 0;
        };
        if let Some(handle_request) = handle_request {
            *handle_request = 0;
        }
        let url = cef_string_into_string(request.url());
        let (prepared_tx, prepared_ch) = ChannelSender::<PreparedSchemeResponse>::bounded(1);
        self.state.borrow_mut().pending = Some(prepared_ch.0);
        if let Some(media_path) = raw_media_request(&url) {
            let raw_media_requester = self.raw_media_requester.clone();
            let wake = self.wake.clone();
            IoTaskPool::get()
                .spawn(async move {
                    let (reply_tx, reply_ch) = ChannelSender::bounded(1);
                    let _ = raw_media_requester.0.send(RawMediaRequest {
                        path: media_path,
                        reply: reply_tx,
                    });
                    if let Some(wake) = &wake {
                        wake();
                    }
                    let resp = reply_ch.0.recv().await.unwrap_or_else(|| {
                        crate::media_raw::denied_raw_media_response(404, "text/plain")
                    });
                    let headers = HeadersResponser {
                        mime_type: resp.mime,
                        status_code: resp.status,
                        headers: resp.headers,
                        response_length: resp.len,
                    };
                    let mut data = DataResponser::default();
                    match resp.file {
                        Some(file) => data.prepare_file(file, resp.len),
                        None => data.prepare(Vec::new(), &None),
                    }
                    let _ = prepared_tx.send(PreparedSchemeResponse { headers, data });
                    callback.cont();
                })
                .detach();
            return 1;
        }
        let requester = self.requester.clone();
        let wake = self.wake.clone();
        IoTaskPool::get()
            .spawn(async move {
                let (tx, ch) = ChannelSender::bounded(1);
                let _ = requester.0.send(CefRequest {
                    uri: String::new(),
                    url,
                    responser: Responser(tx),
                });
                if let Some(wake) = &wake {
                    wake();
                }
                let response = ch.0.recv().await.unwrap_or_default();
                let applied_range = headers_responser::effective_range(
                    response.status_code,
                    response.data.len(),
                    &range,
                )
                .map(|(start, end)| (start, Some(end)));
                let mut headers = HeadersResponser::default();
                headers.prepare(&response, &range);
                let mut data = DataResponser::default();
                data.prepare(response.data, &applied_range);
                let _ = prepared_tx.send(PreparedSchemeResponse { headers, data });
                callback.cont();
            })
            .detach();
        1
    }

    fn response_headers(
        &self,
        response: Option<&mut Response>,
        response_length: Option<&mut i64>,
        _redirect_url: Option<&mut CefString>,
    ) {
        let mut state = self.state.borrow_mut();
        if let Some(rx) = state.pending.take()
            && let Some(prepared) = rx.try_recv()
        {
            state.ready = Some(prepared);
        }
        let Some(prepared) = state.ready.as_ref() else {
            return;
        };
        if let Some(response) = response {
            response.set_mime_type(Some(&prepared.headers.mime_type.as_str().into()));
            response.set_status(prepared.headers.status_code as _);
            for (name, value) in &prepared.headers.headers {
                response.set_header_by_name(
                    Some(&name.as_str().into()),
                    Some(&value.as_str().into()),
                    false as _,
                );
            }
        }
        if let Some(response_length) = response_length {
            *response_length = prepared.headers.response_length as _;
        }
    }

    fn read(
        &self,
        data_out: *mut u8,
        bytes_to_read: c_int,
        bytes_read: Option<&mut c_int>,
        _: Option<&mut ResourceReadCallback>,
    ) -> c_int {
        let Some(bytes_read) = bytes_read else {
            return 0;
        };
        if data_out.is_null() || bytes_to_read <= 0 {
            *bytes_read = 0;
            return 0;
        }
        let mut state = self.state.borrow_mut();
        let Some(prepared) = state.ready.as_mut() else {
            *bytes_read = 0;
            return 0;
        };
        match prepared.data.read(bytes_to_read as _) {
            Some(data) if !data.is_empty() => {
                let n = data.len().min(bytes_to_read as usize);
                unsafe {
                    ptr::copy_nonoverlapping(data.as_ptr(), data_out, n);
                }
                *bytes_read = n as i32;
                1
            }
            _ => {
                *bytes_read = 0;
                0
            }
        }
    }

    #[inline]
    fn get_raw(&self) -> *mut _cef_resource_handler_t {
        self.object.cast()
    }
}

#[cfg(test)]
mod custom_scheme_url_tests {
    use super::asset_load_path_from_request_url_with;
    use crate::embedded_page::{
        CefEmbeddedHost, CefEmbeddedHosts, CefEmbeddedPageEnvConfig, CefSchemeRoute,
        compile_time_cef_embedded_scheme,
    };

    fn test_scheme() -> &'static str {
        compile_time_cef_embedded_scheme()
    }

    fn history_config() -> CefEmbeddedPageEnvConfig {
        CefEmbeddedPageEnvConfig::new(
            test_scheme(),
            CefEmbeddedHosts(vec![CefEmbeddedHost {
                host: "history".to_string(),
                default_document: "history/index.html".to_string(),
            }]),
        )
    }

    fn empty_hosts_config() -> CefEmbeddedPageEnvConfig {
        CefEmbeddedPageEnvConfig::new(test_scheme(), CefEmbeddedHosts::default())
    }

    #[test]
    fn registered_host_root_maps_to_default_embedded_document() {
        let cfg = history_config();
        let p = cfg.scheme_prefix();
        for url in [
            format!("{p}history/"),
            format!("{p}history"),
            format!("{p}history/?q=1"),
            format!("{p}history#frag"),
        ] {
            assert_eq!(
                asset_load_path_from_request_url_with(&url, &cfg),
                "embedded://history/index.html",
                "{url}"
            );
        }
    }

    #[test]
    fn registered_host_subpath_maps_to_embedded() {
        let cfg = history_config();
        let p = cfg.scheme_prefix();
        assert_eq!(
            asset_load_path_from_request_url_with(&format!("{p}history/other/page.html"), &cfg),
            "embedded://history/other/page.html"
        );
    }

    #[test]
    fn registered_host_subpath_normalizes_dot_segments() {
        let cfg = history_config();
        let p = cfg.scheme_prefix();
        assert_eq!(
            asset_load_path_from_request_url_with(
                &format!("{p}history/./wasm/history_app_bg.wasm"),
                &cfg
            ),
            "embedded://history/wasm/history_app_bg.wasm"
        );
    }

    #[test]
    fn custom_host_uses_its_default_document() {
        let cfg = CefEmbeddedPageEnvConfig::new(
            test_scheme(),
            CefEmbeddedHosts(vec![CefEmbeddedHost {
                host: "help".to_string(),
                default_document: "help/index.html".to_string(),
            }]),
        );
        let p = cfg.scheme_prefix();
        assert_eq!(
            asset_load_path_from_request_url_with(&format!("{p}help/"), &cfg),
            "embedded://help/index.html"
        );
        assert_eq!(
            asset_load_path_from_request_url_with(&format!("{p}help/topic.html"), &cfg),
            "embedded://help/topic.html"
        );
    }

    #[test]
    fn unknown_scheme_yields_empty() {
        assert_eq!(
            asset_load_path_from_request_url_with("https://example.com/", &empty_hosts_config()),
            ""
        );
    }

    #[test]
    fn registered_scheme_routes_dispatch_documents_and_assets_while_unregistered_schemes_return_empty()
     {
        let empty = empty_hosts_config();
        assert_eq!(
            asset_load_path_from_request_url_with("git://git/", &empty),
            ""
        );
        assert_eq!(
            asset_load_path_from_request_url_with("file:///tmp/demo.rs", &empty),
            ""
        );

        let config = empty.with_scheme_routes(vec![
            CefSchemeRoute {
                scheme: "file".to_string(),
                host: "files".to_string(),
                default_document: "files/index.html".to_string(),
                trusted_ipc: true,
                extension_free: true,
                register_handler: true,
                strip_self_host: false,
            },
            CefSchemeRoute {
                scheme: "git".to_string(),
                host: "git".to_string(),
                default_document: "git/index.html".to_string(),
                trusted_ipc: false,
                extension_free: false,
                register_handler: false,
                strip_self_host: true,
            },
        ]);
        for (url, expected) in [
            ("file:///tmp/demo.rs", "embedded://files/index.html"),
            ("file:///assets/app.css", "embedded://files/assets/app.css"),
            ("git://git/", "embedded://git/index.html"),
            (
                "git://git/assets/index.css",
                "embedded://git/assets/index.css",
            ),
            ("git:///assets/index.css", "embedded://git/assets/index.css"),
            (
                "git:///tmp/repo?view=branch-changes",
                "embedded://git/index.html",
            ),
        ] {
            assert_eq!(
                asset_load_path_from_request_url_with(url, &config),
                expected
            );
        }
    }
}
