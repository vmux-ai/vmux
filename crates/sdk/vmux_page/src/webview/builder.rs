use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::Waker;

use vmux_ui::favicon::FaviconScheme;
use wry::raw_window_handle::HasWindowHandle;

use crate::page::Page;
use crate::platform::{
    ConfiguredWebViewBuilder, FinalizedWebView, NormalizedWebViewUrl, PlatformContext,
    WebViewRuntimeReady,
};

use super::dom::Dom;
use super::embed::Embedding;
use super::report::PageMessage;
use super::route::{PageRoutes, Route};
use super::shim::{Shim, WRY_HOST_SHIM};
use super::{
    Appearance, CallbackMirror, PageInteractiveState, PageNavigationCommitted, PageRouteState,
    PageSurfaceAppearance, PlatformWebView, WebViewLoadEvent, WebViewPlatformContext, WryWebView,
    WryWebViewState,
};

struct WryProtocolConfig<'a> {
    page: &'static Page,
    appearance: Appearance,
    frame_capability: u64,
    navigation_page: Rc<Cell<&'static Page>>,
    routes: Rc<PageRoutes>,
    platform: &'a PlatformContext,
    load_events: Rc<RefCell<Vec<WebViewLoadEvent>>>,
    waker: Waker,
}

impl From<WryProtocolConfig<'_>> for wry::WebViewBuilder<'static> {
    fn from(config: WryProtocolConfig<'_>) -> Self {
        let builder =
            ConfiguredWebViewBuilder::from((wry::WebViewBuilder::new(), config.platform)).0;
        let frame_capability_script = format!(
            "globalThis.__vmuxFrameCapability='{}';",
            config.frame_capability
        );
        let loaded_page = config.navigation_page.clone();
        let loaded_events = config.load_events;
        let loaded_waker = config.waker;
        let rgba = if config.page.transparent {
            (0, 0, 0, 0)
        } else {
            config.appearance.into()
        };
        let mut builder = builder
            .with_transparent(config.page.transparent)
            .with_background_color(rgba)
            .with_visible(false)
            .with_initialization_script(&frame_capability_script)
            .with_initialization_script(String::from(Shim(WRY_HOST_SHIM)))
            .with_navigation_handler(move |url| {
                let page = config.navigation_page.get();
                let normalized = NormalizedWebViewUrl::from((url.as_str(), page.document_url())).0;
                matches!(
                    Route::try_from((normalized.as_ref(), page)),
                    Ok(Route::Document)
                )
            })
            .with_on_page_load_handler(move |event, url| {
                if matches!(
                    event,
                    wry::PageLoadEvent::Started | wry::PageLoadEvent::Finished
                ) {
                    loaded_events
                        .borrow_mut()
                        .push(WebViewLoadEvent::NavigationCommitted);
                    loaded_waker.wake_by_ref();
                }
                if matches!(event, wry::PageLoadEvent::Finished) {
                    let page = loaded_page.get();
                    let normalized =
                        NormalizedWebViewUrl::from((url.as_str(), page.document_url())).0;
                    if matches!(
                        Route::try_from((normalized.as_ref(), page)),
                        Ok(Route::Document)
                    ) {
                        loaded_events
                            .borrow_mut()
                            .push(WebViewLoadEvent::DocumentFinished);
                        loaded_waker.wake_by_ref();
                    }
                }
            });
        let extra_scheme = config
            .page
            .document_url()
            .split_once("://")
            .map(|(scheme, _)| scheme)
            .filter(|scheme| !matches!(*scheme, "vmux" | "git" | "http" | "https"));
        for scheme in ["vmux", "git"].into_iter().chain(extra_scheme) {
            let routes = config.routes.clone();
            builder =
                builder.with_asynchronous_custom_protocol(scheme.into(), move |_, req, res| {
                    (&*routes).extend([(req, res)]);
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
        window: &impl HasWindowHandle,
        context: &WebViewPlatformContext,
    ) -> Result<(WryWebView, WryWebViewState), wry::Error> {
        self.build_with_runtime(window, vmux_task::TokioRuntime::new(), context)
    }

    pub fn build_with_runtime(
        self,
        window: &impl HasWindowHandle,
        runtime: vmux_task::TokioRuntime,
        context: &WebViewPlatformContext,
    ) -> Result<(WryWebView, WryWebViewState), wry::Error> {
        WebViewRuntimeReady::try_from(())?;
        let blocked = Rc::new(Cell::new(!self.interactive));
        let ipc_epoch = self.embed.ipc_epoch.clone();
        let initial_epoch = ipc_epoch.get();
        let mut instance = self.instance;
        if let Some((scheme, _)) = self.page.document_url().split_once("://")
            && !scheme.is_empty()
            && !matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "ftp" | "file" | "ws" | "wss"
            )
        {
            instance = instance.with_context(FaviconScheme(scheme.to_ascii_lowercase()));
        }
        let dom = Dom::mount(
            self.page.component,
            instance,
            &self.embed,
            blocked.clone(),
            runtime,
        );
        let current_page = Rc::new(Cell::new(self.page));
        let current_appearance = Rc::new(Cell::new(self.appearance));
        let outbox = self.embed.outbox.clone();
        let load_events = Rc::new(RefCell::new(Vec::new()));
        let waker = self.embed.waker.clone();
        let message = PageMessage {
            page: current_page.clone(),
            outbox: outbox.clone(),
            navigation_revision: dom.navigation_revision.clone(),
            ipc_epoch: ipc_epoch.clone(),
            blocked: blocked.clone(),
            reads: dom.reads.clone(),
            waker: self.embed.waker,
            lifecycle: self.embed.lifecycle,
        };
        let routes = Rc::new(PageRoutes {
            page: current_page.clone(),
            appearance: current_appearance.clone(),
            dom: dom.clone(),
            assets: self.embed.assets,
        });
        let raw = wry::WebViewBuilder::from(WryProtocolConfig {
            page: self.page,
            appearance: self.appearance,
            frame_capability: dom.frame_capability,
            navigation_page: current_page.clone(),
            routes,
            platform: &context.0,
            load_events: load_events.clone(),
            waker: waker.clone(),
        })
        .with_ipc_handler(move |request| {
            let uri = request.uri().to_string();
            (&message).extend([(uri.as_str(), request.body().as_str())]);
        })
        .with_url(self.page.document_url())
        .with_bounds(self.bounds)
        .build_as_child(window)?;
        let _ = FinalizedWebView::from(&raw);
        PlatformWebView(&raw).set_appearance(self.appearance, self.page.transparent);
        let mirror = CallbackMirror {
            page: current_page,
            appearance: current_appearance,
            blocked,
            ipc_epoch,
        };
        let handle = WryWebView {
            raw,
            dom,
            outbox,
            waker,
            load_events,
            mirror,
        };
        let state = WryWebViewState {
            route: PageRouteState::from(self.page),
            appearance: PageSurfaceAppearance(self.appearance),
            interactive: PageInteractiveState::new(self.interactive, initial_epoch),
            navigation_committed: PageNavigationCommitted(false),
        };
        Ok((handle, state))
    }
}
