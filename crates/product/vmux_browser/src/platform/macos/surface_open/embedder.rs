use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_winit::EventLoopProxyWrapper;
use vmux_cef::core::prelude::{EmbeddedPageEnvConfig, SchemeRequestSender};
use vmux_cef::prelude::BinIpcEventRawSender;
use vmux_page::webview::mailbox::{PageConsoleSender, PageLifecycleSender, PageMetadataSender};

use super::super::embedder::{PageEmbedder, PageRenderDirtySender, PageWaker, ReadyPageEmbedder};
use super::super::simulator_frame::SimulatorFramePool;
use super::SurfaceOpenPhase;
use crate::scheme_proxy::favicon::FaviconProxySender;
use crate::scheme_proxy::map_tile::MapTileProxySender;

pub(super) struct SurfaceEmbedderPlugin;

impl Plugin for SurfaceEmbedderPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (prepare_core, sync_extras)
                .chain()
                .in_set(SurfaceOpenPhase::Embedder),
        );
    }
}

fn prepare_core(
    requester: Option<Res<SchemeRequestSender>>,
    bin_ipc: Option<Res<BinIpcEventRawSender>>,
    dirty_renders: Option<Res<PageRenderDirtySender>>,
    mailboxes: Query<(
        &PageMetadataSender,
        &PageLifecycleSender,
        &PageConsoleSender,
        &SimulatorFramePool,
    )>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut ready: Single<&mut ReadyPageEmbedder>,
) {
    let Some(requester) = requester.as_deref().cloned() else {
        ready.0 =
            Err("no SchemeRequestSender resource, the CEF custom scheme plugin has not built yet");
        return;
    };
    let Some(bin_ipc) = bin_ipc.as_deref().map(|sender| sender.0.clone()) else {
        ready.0 = Err("no BinIpcEventRawSender resource, the cef ipc plugin has not built yet");
        return;
    };
    let Ok((metadata, lifecycle, console, simulator_frames)) = mailboxes.single() else {
        ready.0 = Err("no page metadata mailboxes");
        return;
    };
    let Some(dirty_renders) = dirty_renders.as_deref() else {
        ready.0 = Err("no page render dirty sender");
        return;
    };
    ready.0 = Ok(PageEmbedder {
        bin_ipc,
        metadata: metadata.clone(),
        lifecycle: lifecycle.clone(),
        console: console.clone(),
        requester,
        embedded_config: EmbeddedPageEnvConfig::default(),
        favicon: None,
        map_tile: None,
        simulator_frames: simulator_frames.clone(),
        waker: PageWaker::from((proxy.as_deref(), Some(dirty_renders))),
    });
}

fn sync_extras(
    mut ready: Single<&mut ReadyPageEmbedder>,
    embedded_config: Option<Res<EmbeddedPageEnvConfig>>,
    favicon: Option<Res<FaviconProxySender>>,
    map_tile: Option<Res<MapTileProxySender>>,
) {
    let Ok(embedder) = ready.0.as_mut() else {
        return;
    };
    embedder.embedded_config = embedded_config.as_deref().cloned().unwrap_or_default();
    embedder.favicon = favicon.as_deref().map(|s| s.0.clone());
    embedder.map_tile = map_tile.as_deref().map(|s| s.0.clone());
}
