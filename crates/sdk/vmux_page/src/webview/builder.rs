use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[cfg(target_os = "macos")]
use wry::WebViewBuilderExtMacos;

use crate::page::Page;

use super::dom::Dom;
use super::embed::Embedding;
use super::report::PageMessage;
use super::route::PageRoutes;
use super::shim::Shim;
use super::{
    Appearance, CallbackMirror, PageInteractiveState, PageNavigationCommitted, PageRouteState,
    PageSurfaceAppearance, PlatformWebView, WebViewLoadEvent, WryWebView, WryWebViewState,
};

struct WryProtocolConfig {
    page: &'static Page,
    appearance: Appearance,
    frame_capability: u64,
    navigation_page: Rc<Cell<&'static Page>>,
    routes: Rc<PageRoutes>,
}

impl From<WryProtocolConfig> for wry::WebViewBuilder<'static> {
    fn from(config: WryProtocolConfig) -> Self {
        let builder = wry::WebViewBuilder::new();
        #[cfg(target_os = "macos")]
        let builder = match super::macos::SharedWebProcess::configuration() {
            Some(webview_config) => builder.with_webview_configuration(webview_config),
            None => builder,
        };
        let frame_capability_script = format!(
            "globalThis.__vmuxFrameCapability='{}';",
            config.frame_capability
        );
        let mut builder = builder
            .with_transparent(config.page.transparent)
            .with_background_color(config.appearance.surface_rgba(config.page.transparent))
            .with_visible(false)
            .with_initialization_script(&frame_capability_script)
            .with_initialization_script(Shim::source())
            .with_navigation_handler(move |url| {
                PageRoutes::serves_document(&url, config.navigation_page.get())
            });
        for scheme in PageRoutes::custom_schemes(config.page) {
            let routes = config.routes.clone();
            builder =
                builder.with_asynchronous_custom_protocol(scheme.into(), move |_, req, res| {
                    routes.serve(req, res);
                });
        }
        builder
    }
}

pub struct WryWebViewBuilder {
    pub page: &'static Page,
    pub bounds: wry::Rect,
    pub embed: Embedding,
    pub instance: crate::Instance,
    pub appearance: Appearance,
    pub interactive: bool,
}

impl WryWebViewBuilder {
    pub fn build(
        self,
        window: &impl wry::raw_window_handle::HasWindowHandle,
    ) -> Result<(WryWebView, WryWebViewState), wry::Error> {
        #[cfg(target_os = "linux")]
        super::linux::Gtk.ensure_initialized()?;
        let blocked = Rc::new(Cell::new(!self.interactive));
        let ipc_epoch = self.embed.ipc_epoch.clone();
        let initial_epoch = ipc_epoch.get();
        let dom = Dom::mount(
            self.page.component,
            self.instance,
            &self.embed,
            blocked.clone(),
        );
        let current_page = Rc::new(Cell::new(self.page));
        let current_appearance = Rc::new(Cell::new(self.appearance));
        let outbox = self.embed.outbox.clone();
        let load_events = Rc::new(RefCell::new(Vec::new()));
        let (waker, loaded_waker) = (self.embed.waker.clone(), self.embed.waker.clone());
        let (loaded_page, loaded_events) = (current_page.clone(), load_events.clone());
        let message = PageMessage::new(
            current_page.clone(),
            outbox.clone(),
            dom.navigation_revision(),
            ipc_epoch.clone(),
            blocked.clone(),
            dom.reads(),
            self.embed.waker,
            self.embed.lifecycle,
        );
        let routes = Rc::new(PageRoutes::new(
            current_page.clone(),
            current_appearance.clone(),
            dom.clone(),
            self.embed.assets,
        ));
        let raw = wry::WebViewBuilder::from(WryProtocolConfig {
            page: self.page,
            appearance: self.appearance,
            frame_capability: dom.frame_capability(),
            navigation_page: current_page.clone(),
            routes,
        })
        .with_on_page_load_handler(move |event, url| {
            if matches!(
                event,
                wry::PageLoadEvent::Started | wry::PageLoadEvent::Finished
            ) {
                loaded_events
                    .borrow_mut()
                    .push(WebViewLoadEvent::NavigationCommitted);
                loaded_waker.wake();
            }
            if matches!(event, wry::PageLoadEvent::Finished)
                && PageRoutes::serves_document(&url, loaded_page.get())
            {
                loaded_events
                    .borrow_mut()
                    .push(WebViewLoadEvent::DocumentFinished);
                loaded_waker.wake();
            }
        })
        .with_ipc_handler(move |request| {
            message.receive(&request.uri().to_string(), request.body())
        })
        .with_url(self.page.document_url())
        .with_bounds(self.bounds)
        .build_as_child(window)?;
        #[cfg(target_os = "macos")]
        {
            super::macos::LinkPreviewPolicy::forbid(&raw);
            super::macos::MacosWebView(&raw).anchor_native_frame();
        }
        PlatformWebView(&raw).set_appearance(self.appearance, self.page.transparent);
        let handle = WryWebView {
            raw,
            dom,
            outbox,
            waker,
            load_events,
            mirror: CallbackMirror {
                page: current_page,
                appearance: current_appearance,
                blocked,
                ipc_epoch,
            },
        };
        let state = WryWebViewState {
            route: PageRouteState { page: self.page },
            appearance: PageSurfaceAppearance(self.appearance),
            interactive: PageInteractiveState::new(self.interactive, initial_epoch),
            navigation_committed: PageNavigationCommitted(false),
        };
        Ok((handle, state))
    }
}
