use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_log::prelude::*;
use bevy_winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use vmux_cef::core::prelude::{
    BinIpcEventRaw, EmbeddedPageEnvConfig, Responser, SchemeRequest, SchemeRequestSender,
    SchemeResponse, asset_load_path_from_request_url_with,
};
use vmux_cef::prelude::BinIpcEventRawSender;
use vmux_channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::time::Clock;
use vmux_page::{AssetReply, Assets, Embedding, LifecycleSink, Outbox};
use vmux_ui::hooks::EventListenerError;

use super::simulator_frame::{SimulatorFramePool, SimulatorFrameProxy, SimulatorFrameRequest};
use crate::scheme_proxy::favicon::{FaviconProxyEnvelope, FaviconProxySender};
use crate::scheme_proxy::map_tile::{MapTileProxyEnvelope, MapTileProxySender};
use vmux_page::webview::mailbox::{
    PageConsoleSender, PageConsoleUpdate, PageLifecycleEnvelope, PageLifecycleSender,
    PageMetadataSender, PageMetadataUpdate,
};

#[derive(Resource, Clone)]
pub(super) struct PageRenderDirtySender {
    pub(super) sender: ChannelSender<Entity>,
    pub(super) wake_pending: Arc<AtomicBool>,
}

#[derive(Resource)]
pub(super) struct PageRenderDirtyReceiver(pub(super) ChannelReceiver<Entity>);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageRenderDirty(pub(super) Entity);

#[derive(SystemParam)]
pub(super) struct PageEmbedderSources<'w, 's> {
    requester: Option<Res<'w, SchemeRequestSender>>,
    embedded_config: Option<Res<'w, EmbeddedPageEnvConfig>>,
    bin_ipc: Option<Res<'w, BinIpcEventRawSender>>,
    favicon: Option<Res<'w, FaviconProxySender>>,
    map_tile: Option<Res<'w, MapTileProxySender>>,
    dirty_renders: Option<Res<'w, PageRenderDirtySender>>,
    mailboxes: Query<
        'w,
        's,
        (
            &'static PageMetadataSender,
            &'static PageLifecycleSender,
            &'static PageConsoleSender,
            &'static SimulatorFramePool,
        ),
    >,
}

impl PageEmbedderSources<'_, '_> {
    pub(super) fn load(
        &self,
        proxy: Option<&EventLoopProxyWrapper>,
    ) -> Result<PageEmbedder, &'static str> {
        let Some(requester) = self.requester.as_deref().cloned() else {
            return Err(
                "no SchemeRequestSender resource, the CEF custom scheme plugin has not built yet",
            );
        };
        let Some(bin_ipc) = self.bin_ipc.as_deref().map(|sender| sender.0.clone()) else {
            return Err("no BinIpcEventRawSender resource, the cef ipc plugin has not built yet");
        };
        let Ok((metadata, lifecycle, console, simulator_frames)) = self.mailboxes.single() else {
            return Err("no page metadata mailboxes");
        };
        let Some(dirty_renders) = self.dirty_renders.as_deref() else {
            return Err("no page render dirty sender");
        };
        Ok(PageEmbedder {
            bin_ipc,
            metadata: metadata.clone(),
            lifecycle: lifecycle.clone(),
            console: console.clone(),
            requester,
            embedded_config: self.embedded_config.as_deref().cloned().unwrap_or_default(),
            favicon: self.favicon.as_deref().cloned(),
            map_tile: self.map_tile.as_deref().cloned(),
            simulator_frames: simulator_frames.clone(),
            waker: PageWaker::from_parts(proxy, Some(dirty_renders)),
        })
    }
}

#[derive(Clone)]
pub(super) struct PageEmbedder {
    bin_ipc: ChannelSender<BinIpcEventRaw>,
    metadata: PageMetadataSender,
    lifecycle: PageLifecycleSender,
    console: PageConsoleSender,
    requester: SchemeRequestSender,
    embedded_config: EmbeddedPageEnvConfig,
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
        let lifecycle_rev = navigation_revision.clone();
        let lifecycle_epoch = ipc_epoch.clone();
        let lifecycle_sender = self.lifecycle.clone();
        let lifecycle_waker = self.waker.clone();
        Embedding {
            outbox: Outbox::from(PageOutbox {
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
            assets: Assets::from(PageAssets {
                requester: self.requester.clone(),
                embedded_config: self.embedded_config.clone(),
                favicon: self.favicon.clone(),
                map_tile: self.map_tile.clone(),
                waker: self.waker.clone(),
                page_url,
                simulator_frames: SimulatorFrameProxy::new(self.simulator_frames.clone()),
            }),
            waker: self.waker.for_entity(entity).task,
            lifecycle: LifecycleSink::new(move |update| {
                let clock = Clock::real();
                let _ = lifecycle_sender.0.send(PageLifecycleEnvelope {
                    at: clock.now(),
                    webview: entity,
                    generation,
                    navigation_revision: lifecycle_rev.get(),
                    ipc_epoch: lifecycle_epoch.get(),
                    update,
                });
                lifecycle_waker.wake();
            }),
            navigation_revision,
            ipc_epoch,
        }
    }
}

#[derive(Clone)]
pub(super) struct PageWaker {
    state: Arc<PageWake>,
    task: std::task::Waker,
}

struct PageWake {
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
    dirty_tx: Option<ChannelSender<Entity>>,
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
        dirty_tx: Option<ChannelSender<Entity>>,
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

    pub(super) fn wake(&self) {
        self.state.wake();
    }
}

impl PageWake {
    fn wake(&self) {
        if let (Some(entity), Some(dirty_tx)) = (self.dirty, self.dirty_tx.as_ref()) {
            let _ = dirty_tx.send(entity);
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
    pub(super) bin_ipc: ChannelSender<BinIpcEventRaw>,
    pub(super) webview: Entity,
    pub(super) generation: u64,
    pub(super) page_url: Rc<RefCell<String>>,
    pub(super) navigation_revision: Rc<Cell<u64>>,
    pub(super) ipc_epoch: Rc<Cell<u64>>,
    pub(super) metadata: PageMetadataSender,
    pub(super) console: PageConsoleSender,
    pub(super) waker: PageWaker,
}

impl From<PageOutbox> for Outbox {
    fn from(outbox: PageOutbox) -> Self {
        let send_bin_ipc = outbox.bin_ipc;
        let send_url = outbox.page_url.clone();
        let send_waker = outbox.waker.clone();
        let page_url = outbox.page_url.clone();
        let title_url = outbox.page_url.clone();
        let title_rev = outbox.navigation_revision.clone();
        let title_epoch = outbox.ipc_epoch.clone();
        let title_metadata = outbox.metadata.clone();
        let title_waker = outbox.waker.clone();
        let favicon_url = outbox.page_url;
        let favicon_rev = outbox.navigation_revision;
        let favicon_epoch = outbox.ipc_epoch;
        let favicon_metadata = outbox.metadata;
        let favicon_waker = outbox.waker;
        let console = outbox.console;
        let webview = outbox.webview;
        let generation = outbox.generation;
        Self::new(move |id, bytes, navigation_revision, ipc_epoch| {
            let result = send_bin_ipc
                .send(BinIpcEventRaw {
                    webview,
                    page_url: send_url.borrow().clone(),
                    surface_generation: Some(generation),
                    navigation_revision: Some(navigation_revision),
                    ipc_epoch: Some(ipc_epoch),
                    id: id.to_string(),
                    payload: bytes.to_vec(),
                })
                .map_err(|_| EventListenerError::Unsupported);
            if result.is_ok() {
                send_waker.wake();
            }
            result
        })
        .with_page(move |url| {
            *page_url.borrow_mut() = url.to_string();
        })
        .with_title(move |title| {
            let _ = title_metadata.0.send(PageMetadataUpdate {
                webview,
                generation,
                navigation_revision: title_rev.get(),
                ipc_epoch: title_epoch.get(),
                page_url: title_url.borrow().clone(),
                title: Some(title.to_string()),
                favicon: None,
            });
            title_waker.wake();
        })
        .with_favicon(move |url| {
            let _ = favicon_metadata.0.send(PageMetadataUpdate {
                webview,
                generation,
                navigation_revision: favicon_rev.get(),
                ipc_epoch: favicon_epoch.get(),
                page_url: favicon_url.borrow().clone(),
                title: None,
                favicon: Some(url.to_string()),
            });
            favicon_waker.wake();
        })
        .with_console(move |level, text| {
            let mapped = if level == "reject" { "error" } else { level };
            let _ = console.0.send(PageConsoleUpdate {
                webview,
                level: mapped.to_string(),
                text: text.to_string(),
            });
        })
    }
}

struct PageAssets {
    requester: SchemeRequestSender,
    embedded_config: EmbeddedPageEnvConfig,
    favicon: Option<FaviconProxySender>,
    map_tile: Option<MapTileProxySender>,
    waker: PageWaker,
    page_url: Rc<RefCell<String>>,
    simulator_frames: SimulatorFrameProxy,
}

impl PageAssets {
    fn forward_response(rx: ChannelReceiver<SchemeResponse>, reply: AssetReply, label: &str) {
        let label = label.to_string();
        bevy_tasks::IoTaskPool::get()
            .spawn(async move {
                match rx.recv().await {
                    Some(response) => reply.respond(
                        response.status_code as u16,
                        &response.mime_type,
                        response.data,
                    ),
                    None => {
                        error!("browser_platform: {label} responder dropped");
                        reply.fail("responder dropped");
                    }
                }
            })
            .detach();
    }

    fn fetch_scheme_asset(&self, url: &str, reply: AssetReply) {
        let uri = asset_load_path_from_request_url_with(url, &self.embedded_config);
        if uri.is_empty() {
            error!("browser_platform: vmux:// url maps to no asset path, url={url}");
            reply.fail("no asset path for url");
            return;
        }
        let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
        if self
            .requester
            .send(SchemeRequest {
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
        self.waker.wake();
        Self::forward_response(rx.0, reply, &format!("vmux:// uri={uri}"));
    }
}

impl From<PageAssets> for Assets {
    fn from(assets: PageAssets) -> Self {
        Self::new(move |url, reply| {
            match FaviconProxyEnvelope::parse(url) {
                Ok(Some(request)) => {
                    if let Some(sender) = &assets.favicon {
                        let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
                        FaviconProxyEnvelope {
                            request,
                            responser: Responser(tx),
                        }
                        .enqueue(sender);
                        assets.waker.wake();
                        PageAssets::forward_response(rx.0, reply, "favicon proxy");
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
                    if let Some(sender) = &assets.map_tile {
                        let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
                        MapTileProxyEnvelope {
                            request,
                            responser: Responser(tx),
                        }
                        .enqueue(sender);
                        assets.waker.wake();
                        PageAssets::forward_response(rx.0, reply, "map tile proxy");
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
            match SimulatorFrameRequest::parse(url, &assets.page_url.borrow()) {
                Ok(Some(request)) => {
                    assets.simulator_frames.fetch(request, reply);
                    return;
                }
                Ok(None) => {}
                Err(error) => {
                    error!("simulator frame asset rejected url={url}: {error}");
                    reply.fail(error);
                    return;
                }
            }
            assets.fetch_scheme_asset(url, reply);
        })
    }
}
