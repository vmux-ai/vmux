use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Wake, Waker};

use bevy_ecs::prelude::*;
use bevy_log::prelude::*;
use bevy_winit::{EventLoopProxy, EventLoopProxyWrapper, WinitUserEvent};
use vmux_cef::core::prelude::{
    BinIpcEventRaw, EmbeddedPageEnvConfig, Responser, SchemeRequest, SchemeRequestSender,
    SchemeResponse, asset_load_path_from_request_url_with,
};
use vmux_ecs::channel::{ChannelReceiver, ChannelSender};
use vmux_ecs::time::{Clock, Instant};
use vmux_page::webview::mailbox::{
    PageConsoleSender, PageConsoleUpdate, PageLifecycleEnvelope, PageLifecycleSender,
    PageMetadataSender, PageMetadataUpdate,
};
use vmux_page::{AssetReply, AssetResponse, Assets, Embedding, LifecycleSink, Outbox};
use vmux_ui::hooks::EventListenerError;

use super::simulator_frame::{
    SimulatorFramePool, SimulatorFrameProxy, SimulatorFrameRequest, SimulatorReplyGuard,
};
use crate::scheme_proxy::favicon::{FaviconProxyEnvelope, FaviconProxyRequest};
use crate::scheme_proxy::map_tile::{MapTileProxyEnvelope, MapTileRequest, TRANSPARENT_PNG};

#[derive(Resource, Clone)]
pub(super) struct PageRenderDirtySender {
    pub(super) sender: ChannelSender<Entity>,
    pub(super) wake_pending: Arc<AtomicBool>,
}

#[derive(Resource)]
pub(super) struct PageRenderDirtyReceiver(pub(super) ChannelReceiver<Entity>);

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PageRenderDirty(pub(super) Entity);

#[derive(Component)]
pub(super) struct ReadyPageEmbedder(pub(super) Result<PageEmbedder, &'static str>);

#[derive(Clone)]
pub(super) struct PageEmbedder {
    pub(super) bin_ipc: ChannelSender<BinIpcEventRaw>,
    pub(super) metadata: PageMetadataSender,
    pub(super) lifecycle: PageLifecycleSender,
    pub(super) console: PageConsoleSender,
    pub(super) requester: SchemeRequestSender,
    pub(super) embedded_config: EmbeddedPageEnvConfig,
    pub(super) favicon: Option<ChannelSender<FaviconProxyEnvelope>>,
    pub(super) map_tile: Option<ChannelSender<MapTileProxyEnvelope>>,
    pub(super) simulator_frames: SimulatorFramePool,
    pub(super) waker: PageWaker,
}

#[derive(Clone)]
pub(super) struct PageWaker {
    state: Arc<PageWake>,
    pub(super) task: Waker,
}

struct PageWake {
    proxy: Option<EventLoopProxy<WinitUserEvent>>,
    dirty_tx: Option<ChannelSender<Entity>>,
    wake_pending: Arc<AtomicBool>,
    dirty: Option<Entity>,
}

impl
    From<(
        Option<&EventLoopProxyWrapper>,
        Option<&PageRenderDirtySender>,
    )> for PageWaker
{
    fn from(
        (proxy, dirty_renders): (
            Option<&EventLoopProxyWrapper>,
            Option<&PageRenderDirtySender>,
        ),
    ) -> Self {
        let state = Arc::new(PageWake {
            proxy: proxy.map(|proxy| (*proxy).clone()),
            dirty_tx: dirty_renders.map(|dirty| dirty.sender.clone()),
            wake_pending: dirty_renders
                .map(|dirty| Arc::clone(&dirty.wake_pending))
                .unwrap_or_else(|| Arc::new(AtomicBool::new(false))),
            dirty: None,
        });
        Self {
            task: Waker::from(state.clone()),
            state,
        }
    }
}

impl From<(&PageWaker, Entity)> for PageWaker {
    fn from((waker, entity): (&PageWaker, Entity)) -> Self {
        let state = Arc::new(PageWake {
            proxy: waker.state.proxy.clone(),
            dirty_tx: waker.state.dirty_tx.clone(),
            wake_pending: Arc::clone(&waker.state.wake_pending),
            dirty: Some(entity),
        });
        Self {
            task: Waker::from(state.clone()),
            state,
        }
    }
}

impl Wake for PageWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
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

impl
    From<(
        &PageEmbedder,
        Entity,
        u64,
        Rc<RefCell<String>>,
        Rc<Cell<u64>>,
        Rc<Cell<u64>>,
    )> for PageOutbox
{
    fn from(
        (embedder, webview, generation, page_url, navigation_revision, ipc_epoch): (
            &PageEmbedder,
            Entity,
            u64,
            Rc<RefCell<String>>,
            Rc<Cell<u64>>,
            Rc<Cell<u64>>,
        ),
    ) -> Self {
        Self {
            bin_ipc: embedder.bin_ipc.clone(),
            webview,
            generation,
            page_url,
            navigation_revision,
            ipc_epoch,
            metadata: embedder.metadata.clone(),
            console: embedder.console.clone(),
            waker: embedder.waker.clone(),
        }
    }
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
        Self {
            send: Rc::new(move |id, bytes, navigation_revision, ipc_epoch| {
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
                    send_waker.task.wake_by_ref();
                }
                result
            }),
            on_page: Some(Rc::new(move |url| {
                *page_url.borrow_mut() = url.to_string();
            })),
            on_title: Some(Rc::new(move |title| {
                let _ = title_metadata.0.send(PageMetadataUpdate {
                    webview,
                    generation,
                    navigation_revision: title_rev.get(),
                    ipc_epoch: title_epoch.get(),
                    page_url: title_url.borrow().clone(),
                    title: Some(title.to_string()),
                    favicon: None,
                });
                title_waker.task.wake_by_ref();
            })),
            on_favicon: Some(Rc::new(move |url| {
                let _ = favicon_metadata.0.send(PageMetadataUpdate {
                    webview,
                    generation,
                    navigation_revision: favicon_rev.get(),
                    ipc_epoch: favicon_epoch.get(),
                    page_url: favicon_url.borrow().clone(),
                    title: None,
                    favicon: Some(url.to_string()),
                });
                favicon_waker.task.wake_by_ref();
            })),
            on_console: Some(Rc::new(move |level, text| {
                let mapped = if level == "reject" { "error" } else { level };
                let _ = console.0.send(PageConsoleUpdate {
                    webview,
                    level: mapped.to_string(),
                    text: text.to_string(),
                });
            })),
        }
    }
}

pub(super) struct PageAssets {
    requester: SchemeRequestSender,
    embedded_config: EmbeddedPageEnvConfig,
    favicon: Option<ChannelSender<FaviconProxyEnvelope>>,
    map_tile: Option<ChannelSender<MapTileProxyEnvelope>>,
    waker: PageWaker,
    page_url: Rc<RefCell<String>>,
    simulator_frames: SimulatorFrameProxy,
}

impl From<(&PageEmbedder, Rc<RefCell<String>>)> for PageAssets {
    fn from((embedder, page_url): (&PageEmbedder, Rc<RefCell<String>>)) -> Self {
        Self {
            requester: embedder.requester.clone(),
            embedded_config: embedder.embedded_config.clone(),
            favicon: embedder.favicon.clone(),
            map_tile: embedder.map_tile.clone(),
            waker: embedder.waker.clone(),
            page_url,
            simulator_frames: SimulatorFrameProxy::from(embedder.simulator_frames.clone()),
        }
    }
}

impl From<PageAssets> for Assets {
    fn from(assets: PageAssets) -> Self {
        Self(Rc::new(move |url, reply| {
            let fail = |reply: AssetReply, reason: &str| {
                let _ = AssetResponse::from((reply, reason));
            };
            let forward = |rx: ChannelReceiver<SchemeResponse>, reply: AssetReply| {
                bevy_tasks::IoTaskPool::get()
                    .spawn(async move {
                        let _ = match rx.recv().await {
                            Some(r) => AssetResponse::from((
                                reply,
                                r.status_code as u16,
                                r.mime_type.as_str(),
                                r.data,
                            )),
                            None => AssetResponse::from((reply, "responder dropped")),
                        };
                    })
                    .detach();
            };
            match FaviconProxyRequest::try_from(url) {
                Ok(request) => {
                    let Some(sender) = &assets.favicon else {
                        return fail(reply, "favicon proxy unavailable");
                    };
                    let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
                    if let Err(err) = sender.send(FaviconProxyEnvelope {
                        request,
                        responser: Responser(tx),
                    }) {
                        let _ = err.value.responser.0.send(SchemeResponse {
                            mime_type: "text/plain".into(),
                            status_code: 404,
                            data: Vec::new(),
                        });
                    }
                    assets.waker.task.wake_by_ref();
                    return forward(rx.0, reply);
                }
                Err(Some(error)) => return fail(reply, error),
                Err(None) => {}
            }
            match MapTileRequest::try_from(url) {
                Ok(request) => {
                    let Some(sender) = &assets.map_tile else {
                        return fail(reply, "map tile proxy unavailable");
                    };
                    let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
                    if let Err(err) = sender.send(MapTileProxyEnvelope {
                        request,
                        responser: Responser(tx),
                    }) {
                        let _ = err.value.responser.0.send(SchemeResponse {
                            mime_type: "image/png".into(),
                            status_code: 200,
                            data: TRANSPARENT_PNG.to_vec(),
                        });
                    }
                    assets.waker.task.wake_by_ref();
                    return forward(rx.0, reply);
                }
                Err(Some(error)) => return fail(reply, error),
                Err(None) => {}
            }
            match SimulatorFrameRequest::try_from((url, assets.page_url.borrow().as_str())) {
                Ok(request) => {
                    let _ = SimulatorReplyGuard::from((&assets.simulator_frames, request, reply));
                    return;
                }
                Err(Some(error)) => return fail(reply, error),
                Err(None) => {}
            }
            let uri = asset_load_path_from_request_url_with(url, &assets.embedded_config);
            if uri.is_empty() {
                error!("browser_platform: vmux:// url maps to no asset path, url={url}");
                return fail(reply, "no asset path for url");
            }
            let (tx, rx) = ChannelSender::<SchemeResponse>::bounded(1);
            if assets
                .requester
                .send(SchemeRequest {
                    uri: uri.clone(),
                    url: url.to_string(),
                    responser: Responser(tx),
                })
                .is_err()
            {
                error!("browser_platform: vmux:// request channel closed, uri={uri}");
                return fail(reply, "request channel closed");
            }
            assets.waker.task.wake_by_ref();
            forward(rx.0, reply);
        }))
    }
}

pub(super) struct BuiltEmbedding(pub(super) Embedding);

impl From<(&PageEmbedder, Entity, u64, String)> for BuiltEmbedding {
    fn from((embedder, entity, generation, url): (&PageEmbedder, Entity, u64, String)) -> Self {
        let page_url = Rc::new(RefCell::new(url));
        let navigation_revision = Rc::new(Cell::new(1));
        let ipc_epoch = Rc::new(Cell::new(1));
        let (lifecycle_rev, lifecycle_epoch) = (navigation_revision.clone(), ipc_epoch.clone());
        let (lifecycle_sender, lifecycle_waker) =
            (embedder.lifecycle.clone(), embedder.waker.clone());
        Self(Embedding {
            outbox: Outbox::from(PageOutbox::from((
                embedder,
                entity,
                generation,
                page_url.clone(),
                navigation_revision.clone(),
                ipc_epoch.clone(),
            ))),
            assets: Assets::from(PageAssets::from((embedder, page_url))),
            waker: PageWaker::from((&embedder.waker, entity)).task,
            lifecycle: LifecycleSink(Rc::new(move |update| {
                let _ = lifecycle_sender.0.send(PageLifecycleEnvelope {
                    at: Instant::from(&Clock::default()),
                    webview: entity,
                    generation,
                    navigation_revision: lifecycle_rev.get(),
                    ipc_epoch: lifecycle_epoch.get(),
                    update,
                });
                lifecycle_waker.task.wake_by_ref();
            })),
            navigation_revision,
            ipc_epoch,
        })
    }
}
