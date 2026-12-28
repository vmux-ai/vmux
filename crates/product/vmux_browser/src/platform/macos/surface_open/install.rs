use std::mem;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_log::prelude::*;
use bevy_time::prelude::*;
use bevy_winit::EventLoopProxyWrapper;
use vmux_cef::core::prelude::{
    BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
};
use vmux_contract::layout::surface::{SurfaceHandoff, SurfaceHandoffFailed};
use vmux_ecs::time::Clock;
use vmux_page::{
    PageCatalog, PageInteractiveState, PageNavigationCommitted, PageRouteState,
    PageSurfaceAppearance, PlatformWebView, WryWebViews,
};

use super::super::MacosUpdateSet;
use super::super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::super::page_discovery::OpenScratch;
use super::super::presentation::PaintsInFront;
use super::super::renderer::PageRenderer;
use super::{
    BuiltSurface, BuiltSurfaceQueue, InstalledSurface, ReplacedSurfaceComponents, SurfaceOpenPhase,
};
use crate::HostedPageLifecycle;

pub(super) struct SurfaceInstallPlugin;

impl Plugin for SurfaceInstallPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            retire_released_surfaces.in_set(MacosUpdateSet::Retire),
        )
        .add_systems(
            Update,
            attach_built_surfaces.in_set(SurfaceOpenPhase::Install),
        )
        .add_systems(
            Update,
            (mark_built_handoffs, ApplyDeferred)
                .chain()
                .in_set(SurfaceOpenPhase::Handoff),
        );
    }
}

fn attach_built_surfaces(
    mut queue: NonSendMut<BuiltSurfaceQueue>,
    catalog: NonSend<PageCatalog>,
    mut views: NonSendMut<WryWebViews>,
    mut renderer: NonSendMut<PageRenderer>,
    mut browsers: NonSendMut<Browsers>,
    clock: Res<Clock>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    for entity in queue.failed.drain(..) {
        commands.entity(entity).insert(SurfaceHandoffFailed);
    }
    let now = clock.now();
    for BuiltSurface {
        build,
        generation,
        surface,
        mut webview_state,
        appearance,
    } in queue.built.drain(..)
    {
        let entity = build.entity;
        let page = catalog.page(build.registration.id);
        let placement = build.registration.placement;
        if build.replacing {
            commands
                .entity(entity)
                .remove::<ReplacedSurfaceComponents>();
        }
        webview_state.interactive.sync_pending |= build.blocked;
        let ipc_epoch = webview_state.interactive.ipc_epoch;
        let navigation_revision = surface.navigation_revision();
        if PaintsInFront::from(placement).0 {
            PlatformWebView(&surface.raw).raise_above_layers();
        }
        browsers.set_externally_hosted(entity);
        info!(
            "browser_platform: hosting {} for {entity:?} as {placement:?}, {appearance:?}",
            page.url
        );
        renderer.install_page(&mut views, entity, surface, now, proxy.as_deref());
        commands.entity(entity).insert((
            webview_state,
            HostedSurface {
                placement,
                page,
                window: build.window_entity,
                url: build.url,
            },
            HostedSurfaceGeneration(generation),
            HostedPageLifecycle::default(),
            BinIpcEpoch(ipc_epoch),
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(navigation_revision),
        ));
        commands.write_message(InstalledSurface(entity));
    }
}

fn mark_built_handoffs(
    mut installed: PopulatedMessageReader<InstalledSurface>,
    mut handoffs: Query<&mut SurfaceHandoff>,
    time: Res<Time>,
) {
    let elapsed = Duration::from_secs_f64(time.elapsed_secs_f64());
    for event in installed.read() {
        if let Ok(mut handoff) = handoffs.get_mut(event.0) {
            handoff.baseline_navigation_revision = 0;
            handoff.navigation_started = true;
            handoff.started_at = elapsed;
        }
    }
}

fn retire_released_surfaces(
    mut views: NonSendMut<WryWebViews>,
    mut renderer: NonSendMut<PageRenderer>,
    mut browsers: NonSendMut<Browsers>,
    clock: Res<Clock>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut scratch: Single<&mut OpenScratch>,
    mut commands: Commands,
) {
    let released = mem::take(&mut scratch.discovery.released);
    if released.is_empty() {
        return;
    }
    let now = clock.now();
    for entity in &released {
        renderer.retire_page(&mut views, *entity, now, proxy.as_deref());
        browsers.unset_externally_hosted(*entity);
    }
    for entity in released {
        scratch.active_waiting.remove(&entity);
        commands.entity(entity).try_remove::<(
            ReplacedSurfaceComponents,
            PageRouteState,
            PageSurfaceAppearance,
            PageInteractiveState,
            PageNavigationCommitted,
        )>();
    }
}
