use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::ecs::system::SystemParam;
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

use super::simulator_frame::{SimulatorFramePool, SimulatorFrameProxy, SimulatorFrameRequest};
use crate::scheme_proxy::favicon::{FaviconProxyEnvelope, FaviconProxySender};
use crate::scheme_proxy::map_tile::{MapTileProxyEnvelope, MapTileProxySender};
use vmux_webview::mailbox::{
    PageConsoleSender, PageConsoleUpdate, PageLifecycleEnvelope, PageLifecycleSender,
    PageMetadataSender, PageMetadataUpdate,
};

#[derive(Resource, Clone)]
pub(super) struct PageRenderDirtySender {
    pub(super) sender: async_channel::Sender<Entity>,
    pub(super) wake_pending: Arc<AtomicBool>,
}

#[derive(Resource)]
pub(super) struct PageRenderDirtyReceiver(pub(super) async_channel::Receiver<Entity>);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageRenderDirty(pub(super) Entity);

#[derive(SystemParam)]
pub(super) struct PageEmbedderSources<'w, 's> {
    requester: Option<Res<'w, Requester>>,
    bin_ipc: Option<Res<'w, BinIpcEventRawSender>>,
    favicon: Option<Res<'w, FaviconProxySender>>,
    map_tile: Option<Res<'w, MapTileProxySender>>,
    dirty_renders: Option<Res<'w, PageRenderDirtySender>>,
    simulator_frames: Option<Res<'w, SimulatorFramePool>>,
    mailboxes: Query<
        'w,
        's,
        (
            &'static PageMetadataSender,
            &'static PageLifecycleSender,
            &'static PageConsoleSender,
        ),
    >,
}

impl PageEmbedderSources<'_, '_> {
    pub(super) fn load(
        &self,
        proxy: Option<&EventLoopProxyWrapper>,
    ) -> Result<PageEmbedder, &'static str> {
        let Some(requester) = self.requester.as_deref().cloned() else {
            return Err("no Requester resource, the CEF custom scheme plugin has not built yet");
        };
        let Some(bin_ipc) = self.bin_ipc.as_deref().map(|sender| sender.0.clone()) else {
            return Err("no BinIpcEventRawSender resource, the cef ipc plugin has not built yet");
        };
        let Ok((metadata, lifecycle, console)) = self.mailboxes.single() else {
            return Err("no page metadata mailboxes");
        };
        let Some(dirty_renders) = self.dirty_renders.as_deref() else {
            return Err("no page render dirty sender");
        };
        let Some(simulator_frames) = self.simulator_frames.as_deref().cloned() else {
            return Err("no simulator frame pool");
        };
        Ok(PageEmbedder {
            bin_ipc,
            metadata: metadata.clone(),
            lifecycle: lifecycle.clone(),
            console: console.clone(),
            requester,
            favicon: self.favicon.as_deref().cloned(),
            map_tile: self.map_tile.as_deref().cloned(),
            simulator_frames,
            waker: PageWaker::from_parts(proxy, Some(dirty_renders)),
        })
    }
}

#[derive(Clone)]
pub(super) struct PageEmbedder {
    bin_ipc: async_channel::Sender<BinIpcEventRaw>,
    metadata: PageMetadataSender,
    lifecycle: PageLifecycleSender,
    console: PageConsoleSender,
    requester: Requester,
    favicon: Option<FaviconProxySender>,
    map_tile: Option<MapTileProxySender>,
    simulator_frames: SimulatorFramePool,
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
                simulator_frames: SimulatorFrameProxy::new(self.simulator_frames.clone()),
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
    dirty_tx: Option<async_channel::Sender<Entity>>,
    wake_pending: Arc<AtomicBool>,
    dirty: Option<Entity>,
}

impl PageWaker {
    #[cfg(test)]
    pub(super) fn from_proxy(proxy: Option<&EventLoopProxyWrapper>) -> Self {
        Self::from_parts(proxy, None)
    }

    pub(super) fn from_parts(
        proxy: Option<&EventLoopProxyWrapper>,
        dirty_renders: Option<&PageRenderDirtySender>,
    ) -> Self {
        Self::new(
            proxy.map(|proxy| (*proxy).clone()),
            dirty_renders.map(|dirty| dirty.sender.clone()),
            dirty_renders
                .map(|dirty| Arc::clone(&dirty.wake_pending))
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false))),
            None,
        )
    }

    pub(super) fn for_entity(&self, entity: Entity) -> Self {
        Self::new(
            self.state.proxy.clone(),
            self.state.dirty_tx.clone(),
            Arc::clone(&self.state.wake_pending),
            Some(entity),
        )
    }

    fn new(
        proxy: Option<EventLoopProxy<WinitUserEvent>>,
        dirty_tx: Option<async_channel::Sender<Entity>>,
        wake_pending: Arc<AtomicBool>,
        dirty: Option<Entity>,
    ) -> Self {
        let state = Arc::new(PageWake {
            proxy,
            dirty_tx,
            wake_pending,
            dirty,
        });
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
        if let (Some(entity), Some(dirty_tx)) = (self.dirty, self.dirty_tx.as_ref()) {
            let _ = dirty_tx.try_send(entity);
        }
        let Some(proxy) = self.proxy.as_ref() else {
            return;
        };
        if self.wake_pending.swap(true, Ordering::AcqRel) {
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
        match FaviconProxyEnvelope::parse(url) {
            Ok(Some(request)) => {
                if let Some(sender) = &self.favicon {
                    let (tx, rx) = async_channel::bounded::<CefResponse>(1);
                    FaviconProxyEnvelope {
                        request,
                        responser: Responser(tx),
                    }
                    .enqueue(sender);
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
        match MapTileProxyEnvelope::parse(url) {
            Ok(Some(request)) => {
                if let Some(sender) = &self.map_tile {
                    let (tx, rx) = async_channel::bounded::<CefResponse>(1);
                    MapTileProxyEnvelope {
                        request,
                        responser: Responser(tx),
                    }
                    .enqueue(sender);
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
