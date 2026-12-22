use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use bevy::prelude::*;
use bevy::winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::core::prelude::{
    BinIpcEventRaw, CefRequest, CefResponse, Requester, Responser, asset_load_path_from_request_url,
};
use bevy_cef::prelude::BinIpcEventRawSender;
use vmux_ecs::time::Clock;
use vmux_page::{
    AssetReply, Assets as RendererAssets, Embedding, LifecycleSink, LifecycleUpdate,
    Outbox as RendererOutbox, Wake as RendererWake,
};
use vmux_ui::hooks::EventListenerError;

use super::simulator_frame::{SimulatorFrameProxy, SimulatorFrameRequest};
use crate::page_mailbox::{
    PageConsoleSender, PageConsoleUpdate, PageLifecycleEnvelope, PageLifecycleSender,
    PageMetadataSender, PageMetadataUpdate,
};
use crate::platform::SchemeProxy;
use crate::platform::favicon::{FaviconProxyRequest, FaviconProxySender};
use crate::platform::map_tile::{MapTileProxySender, MapTileRequest};

static PAGE_WAKE_PENDING: AtomicBool = AtomicBool::new(false);
pub(super) static PAGE_RENDER_DIRTY: LazyLock<Mutex<HashSet<Entity>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[derive(Clone)]
pub(super) struct PageEmbedder {
    bin_ipc: async_channel::Sender<BinIpcEventRaw>,
    metadata: PageMetadataSender,
    lifecycle: PageLifecycleSender,
    console: PageConsoleSender,
    requester: Requester,
    favicon: Option<FaviconProxySender>,
    map_tile: Option<MapTileProxySender>,
    waker: PageWaker,
}

impl PageEmbedder {
    pub(super) fn embed(&self, entity: Entity, url: &str, generation: u64) -> Embedding {
        let page_url = Rc::new(RefCell::new(url.to_string()));
        let navigation_revision = Rc::new(Cell::new(1));
        let ipc_epoch = Rc::new(Cell::new(1));
        Embedding {
            outbox: Rc::new(PageOutbox {
                bin_ipc: self.bin_ipc.clone(),
                webview: entity,
                generation,
                page_url: page_url.clone(),
                navigation_revision: navigation_revision.clone(),
                ipc_epoch: ipc_epoch.clone(),
                metadata: self.metadata.clone(),
                console: self.console.clone(),
                waker: self.waker.clone(),
            }),
            assets: Rc::new(PageAssets {
                requester: self.requester.clone(),
                favicon: self.favicon.clone(),
                map_tile: self.map_tile.clone(),
                waker: self.waker.clone(),
                page_url,
                simulator_frames: SimulatorFrameProxy::default(),
            }),
            waker: Rc::new(self.waker.for_entity(entity)),
            lifecycle: Rc::new(PageLifecycleOutbox {
                webview: entity,
                generation,
                navigation_revision: navigation_revision.clone(),
                ipc_epoch: ipc_epoch.clone(),
                sender: self.lifecycle.clone(),
                waker: self.waker.clone(),
            }),
            navigation_revision,
            ipc_epoch,
        }
    }

    pub(super) fn load(
        requester: Option<&Requester>,
        bin_ipc: Option<&BinIpcEventRawSender>,
        favicon: Option<&FaviconProxySender>,
        map_tile: Option<&MapTileProxySender>,
        metadata: Option<&PageMetadataSender>,
        lifecycle: Option<&PageLifecycleSender>,
        console: Option<&PageConsoleSender>,
        proxy: Option<&EventLoopProxyWrapper>,
    ) -> Result<Self, &'static str> {
        let Some(requester) = requester.cloned() else {
            return Err("no Requester resource, the CEF custom scheme plugin has not built yet");
        };
        let Some(bin_ipc) = bin_ipc.map(|sender| sender.0.clone()) else {
            return Err("no BinIpcEventRawSender resource, the cef ipc plugin has not built yet");
        };
        let metadata = metadata.ok_or("no page metadata sender")?.clone();
        let lifecycle = lifecycle.ok_or("no page lifecycle sender")?.clone();
        let console = console.ok_or("no page console sender")?.clone();

        Ok(Self {
            bin_ipc,
            metadata,
            lifecycle,
            console,
            requester,
            favicon: favicon.cloned(),
            map_tile: map_tile.cloned(),
            waker: PageWaker::from_proxy(proxy),
        })
    }
}

struct PageLifecycleOutbox {
    webview: Entity,
    generation: u64,
    navigation_revision: Rc<Cell<u64>>,
    ipc_epoch: Rc<Cell<u64>>,
    sender: PageLifecycleSender,
    waker: PageWaker,
}

impl LifecycleSink for PageLifecycleOutbox {
    fn update(&self, update: LifecycleUpdate) {
        let clock = Clock::real();
        self.sender.0.send(PageLifecycleEnvelope {
            at: clock.now(),
            webview: self.webview,
            generation: self.generation,
            navigation_revision: self.navigation_revision.get(),
            ipc_epoch: self.ipc_epoch.get(),
            update,
        });
        RendererWake::wake(&self.waker);
    }
}

#[derive(Clone)]
pub(super) struct PageWaker {
    state: Arc<PageWake>,
    task: std::task::Waker,
}

struct PageWake {
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
    dirty: Option<Entity>,
}

impl PageWaker {
    pub(super) fn accept_wakes() {
        PAGE_WAKE_PENDING.store(false, Ordering::Release);
    }

    pub(super) fn from_proxy(proxy: Option<&EventLoopProxyWrapper>) -> Self {
        Self::new(proxy.map(|proxy| (*proxy).clone()), None)
    }

    fn for_entity(&self, entity: Entity) -> Self {
        Self::new(self.state.proxy.clone(), Some(entity))
    }

    fn new(proxy: Option<EventLoopProxy<WinitUserEvent>>, dirty: Option<Entity>) -> Self {
        let state = Arc::new(PageWake { proxy, dirty });
        Self {
            task: std::task::Waker::from(state.clone()),
            state,
        }
    }
}

impl RendererWake for PageWaker {
    fn wake(&self) {
        self.state.wake();
    }

    fn task_waker(&self) -> std::task::Waker {
        self.task.clone()
    }
}

impl PageWake {
    fn wake(&self) {
        if let Some(entity) = self.dirty {
            PAGE_RENDER_DIRTY
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(entity);
        }
        let Some(proxy) = self.proxy.as_ref() else {
            return;
        };
        if PAGE_WAKE_PENDING.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}

impl std::task::Wake for PageWake {
    fn wake(self: Arc<Self>) {
        PageWake::wake(self.as_ref());
    }

    fn wake_by_ref(self: &Arc<Self>) {
        PageWake::wake(self.as_ref());
    }
}

pub(super) struct PageOutbox {
    pub(super) bin_ipc: async_channel::Sender<BinIpcEventRaw>,
    pub(super) webview: Entity,
    pub(super) generation: u64,
    pub(super) page_url: Rc<RefCell<String>>,
    pub(super) navigation_revision: Rc<Cell<u64>>,
    pub(super) ipc_epoch: Rc<Cell<u64>>,
    pub(super) metadata: PageMetadataSender,
    pub(super) console: PageConsoleSender,
    pub(super) waker: PageWaker,
}

impl RendererOutbox for PageOutbox {
    fn send(
        &self,
        id: &str,
        bytes: &[u8],
        navigation_revision: u64,
        ipc_epoch: u64,
    ) -> Result<(), EventListenerError> {
        let result = self
            .bin_ipc
            .send_blocking(BinIpcEventRaw {
                webview: self.webview,
                page_url: self.page_url.borrow().clone(),
                surface_generation: Some(self.generation),
                navigation_revision: Some(navigation_revision),
                ipc_epoch: Some(ipc_epoch),
                id: id.to_string(),
                payload: bytes.to_vec(),
            })
            .map_err(|_| EventListenerError::Unsupported);
        if result.is_ok() {
            RendererWake::wake(&self.waker);
        }
        result
    }

    fn set_page(&self, url: &str) {
        *self.page_url.borrow_mut() = url.to_string();
    }

    fn set_title(&self, title: &str) {
        self.metadata.0.send(PageMetadataUpdate {
            webview: self.webview,
            generation: self.generation,
            navigation_revision: self.navigation_revision.get(),
            ipc_epoch: self.ipc_epoch.get(),
            page_url: self.page_url.borrow().clone(),
            title: Some(title.to_string()),
            favicon: None,
        });
        RendererWake::wake(&self.waker);
    }

    fn set_favicon(&self, url: &str) {
        self.metadata.0.send(PageMetadataUpdate {
            webview: self.webview,
            generation: self.generation,
            navigation_revision: self.navigation_revision.get(),
            ipc_epoch: self.ipc_epoch.get(),
            page_url: self.page_url.borrow().clone(),
            title: None,
            favicon: Some(url.to_string()),
        });
        RendererWake::wake(&self.waker);
    }

    fn on_console(&self, level: &str, text: &str) {
        let mapped = if level == "reject" { "error" } else { level };
        self.console.0.send(PageConsoleUpdate {
            webview: self.webview,
            level: mapped.to_string(),
            text: text.to_string(),
        });
    }
}

struct PageAssets {
    requester: Requester,
    favicon: Option<FaviconProxySender>,
    map_tile: Option<MapTileProxySender>,
    waker: PageWaker,
    page_url: Rc<RefCell<String>>,
    simulator_frames: SimulatorFrameProxy,
}

impl PageAssets {
    fn forward_response(rx: async_channel::Receiver<CefResponse>, reply: AssetReply, label: &str) {
        let label = label.to_string();
        bevy::tasks::IoTaskPool::get()
            .spawn(async move {
                match rx.recv().await {
                    Ok(response) => reply.respond(
                        response.status_code as u16,
                        &response.mime_type,
                        response.data,
                    ),
                    Err(_) => {
                        error!("browser_platform: {label} responder dropped");
                        reply.fail("responder dropped");
                    }
                }
            })
            .detach();
    }
}

impl RendererAssets for PageAssets {
    fn fetch(&self, url: &str, reply: AssetReply) {
        match FaviconProxyRequest::parse(url) {
            Ok(Some(request)) => {
                if let Some(sender) = &self.favicon {
                    let (tx, rx) = async_channel::bounded::<CefResponse>(1);
                    request.enqueue(sender, Responser(tx));
                    RendererWake::wake(&self.waker);
                    Self::forward_response(rx, reply, "favicon proxy");
                } else {
                    reply.fail("favicon proxy unavailable");
                }
                return;
            }
            Ok(None) => {}
            Err(error) => {
                error!("favicon proxy asset rejected url={url}: {error}");
                reply.fail(error);
                return;
            }
        }
        match MapTileRequest::parse(url) {
            Ok(Some(request)) => {
                if let Some(sender) = &self.map_tile {
                    let (tx, rx) = async_channel::bounded::<CefResponse>(1);
                    request.enqueue(sender, Responser(tx));
                    RendererWake::wake(&self.waker);
                    Self::forward_response(rx, reply, "map tile proxy");
                } else {
                    reply.fail("map tile proxy unavailable");
                }
                return;
            }
            Ok(None) => {}
            Err(error) => {
                error!("map tile asset rejected url={url}: {error}");
                reply.fail(error);
                return;
            }
        }
        match SimulatorFrameRequest::parse(url, &self.page_url.borrow()) {
            Ok(Some(request)) => {
                self.simulator_frames.fetch(request, reply);
                return;
            }
            Ok(None) => {}
            Err(error) => {
                error!("simulator frame asset rejected url={url}: {error}");
                reply.fail(error);
                return;
            }
        }
        let uri = asset_load_path_from_request_url(url);
        if uri.is_empty() {
            error!("browser_platform: vmux:// url maps to no asset path, url={url}");
            reply.fail("no asset path for url");
            return;
        }
        let (tx, rx) = async_channel::bounded::<CefResponse>(1);
        if self
            .requester
            .send_blocking(CefRequest {
                uri: uri.clone(),
                url: url.to_string(),
                responser: Responser(tx),
            })
            .is_err()
        {
            error!("browser_platform: vmux:// request channel closed, uri={uri}");
            reply.fail("request channel closed");
            return;
        }
        RendererWake::wake(&self.waker);
        bevy::tasks::IoTaskPool::get()
            .spawn(async move {
                match rx.recv().await {
                    Ok(response) => reply.respond(
                        response.status_code as u16,
                        &response.mime_type,
                        response.data,
                    ),
                    Err(_) => {
                        error!("browser_platform: vmux:// responder dropped, uri={uri}");
                        reply.fail("responder dropped");
                    }
                }
            })
            .detach();
    }
}
