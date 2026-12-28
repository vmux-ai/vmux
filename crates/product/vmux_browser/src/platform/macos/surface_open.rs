use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::world::EntityRef;
use bevy_log::prelude::*;
use bevy_time::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_winit::{EventLoopProxyWrapper, WINIT_WINDOWS};
use vmux_cef::core::prelude::{
    BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
};
use vmux_cef::prelude::HostWindow;
use vmux_contract::ResolvedColorScheme;
use vmux_contract::layout::surface::{
    SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady,
    SurfacePresentationReady, SurfaceTransitionReady, WarmPageSpare,
};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageReady;
use vmux_ecs::time::Clock;
use vmux_page::{
    LayoutOverlayRenderers, PageCatalog, PageInteractiveState, PageNavigationCommitted,
    PagePlacement, PageRegistration, PageRouteState, PageSurfaceAppearance, PlatformWebView,
    WryWebViewBuilder, WryWebViews,
};

use super::MacosUpdateSet;
use super::embedder::PageEmbedderSources;
use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::page_discovery::OpenScratch;
use super::presentation::Placement;
use super::renderer::PageRenderer;
use crate::HostedPageLifecycle;
use crate::present::WindowFrameQueries;

type ReplacedSurfaceComponents = (
    HostedSurface,
    HostedSurfaceGeneration,
    HostedPageLifecycle,
    BinIpcEpoch,
    BinIpcSurfaceGeneration,
    BinIpcNavigationRevision,
    PageReady,
    SurfacePaintReady,
    SurfacePresentationReady,
    SurfaceTransitionReady,
);

#[derive(Message, Clone)]
struct ResolvedSurface {
    entity: Entity,
    registration: PageRegistration,
    window_entity: Entity,
    current: Option<HostedSurface>,
    reactivating: bool,
    baseline_navigation_revision: u64,
    instance_changed: bool,
    url: String,
    blocked: bool,
    has_surface: bool,
}

#[derive(Message, Clone)]
struct PendingSurfaceBuild {
    entity: Entity,
    registration: PageRegistration,
    window_entity: Entity,
    replacing: bool,
    url: String,
    blocked: bool,
}

impl From<&ResolvedSurface> for PendingSurfaceBuild {
    fn from(item: &ResolvedSurface) -> Self {
        Self {
            entity: item.entity,
            registration: item.registration,
            window_entity: item.window_entity,
            replacing: item.current.is_some(),
            url: item.url.clone(),
            blocked: item.blocked,
        }
    }
}

pub(super) struct SurfaceOpenPlugin;

impl Plugin for SurfaceOpenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .init_non_send::<PageCatalog>()
            .add_message::<ResolvedSurface>()
            .add_message::<PendingSurfaceBuild>()
            .add_systems(
                Update,
                retire_released_surfaces.in_set(MacosUpdateSet::Retire),
            )
            .add_systems(
                Update,
                (
                    resolve_wanted,
                    reuse_or_queue_wanted,
                    build_wanted,
                    bevy_ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(MacosUpdateSet::Open),
            );
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct SurfaceOpenContext<'w, 's> {
    state: ParamSet<
        'w,
        's,
        (
            Query<
                'w,
                's,
                EntityRef<'static>,
                (
                    Without<bevy_ecs::resource::IsResource>,
                    Without<OpenScratch>,
                ),
            >,
            (
                NonSendMut<'w, WryWebViews>,
                NonSendMut<'w, PageRenderer>,
                Query<
                    'w,
                    's,
                    (
                        &'static mut PageRouteState,
                        &'static mut PageInteractiveState,
                    ),
                >,
            ),
            NonSendMut<'w, Browsers>,
            Query<'w, 's, &'static mut SurfaceHandoff>,
        ),
    >,
    proxy: Option<Res<'w, EventLoopProxyWrapper>>,
    catalog: NonSend<'w, PageCatalog>,
    overlays: Option<NonSend<'w, LayoutOverlayRenderers>>,
    ticks: bevy_ecs::system::SystemChangeTick,
    time: Res<'w, Time>,
    clock: Res<'w, Clock>,
    scratch: Single<'w, 's, &'static mut OpenScratch>,
    commands: Commands<'w, 's>,
}

impl SurfaceOpenContext<'_, '_> {
    fn host_window(&mut self, entity: Entity) -> Option<Entity> {
        let entities = self.state.p0();
        let mut current = entity;
        loop {
            let entity = entities.get(current).ok()?;
            if let Some(host) = entity.get::<HostWindow>() {
                return Some(host.0);
            }
            current = entity.get::<ChildOf>().map(Relationship::get)?;
        }
    }

    fn report_waiting(&mut self, reason: &str) {
        if !self.scratch.reported_waiting {
            self.scratch.reported_waiting = true;
            info!("browser_platform: waiting, {reason}");
        }
    }

    fn install_built_surface(
        &mut self,
        build: &PendingSurfaceBuild,
        generation: u64,
        surface: vmux_page::WryWebView,
        mut webview_state: vmux_page::WryWebViewState,
        appearance: vmux_page::Appearance,
        elapsed: Duration,
    ) {
        let entity = build.entity;
        let page = self.catalog.page(build.registration.id);
        let placement = build.registration.placement;
        if build.replacing {
            self.commands
                .entity(entity)
                .remove::<ReplacedSurfaceComponents>();
        }
        webview_state.interactive.sync_pending |= build.blocked;
        let ipc_epoch = webview_state.interactive.ipc_epoch;
        let navigation_revision = surface.navigation_revision();
        if Placement::paints_in_front(placement) {
            PlatformWebView(&surface.raw).raise_above_layers();
        }
        self.state.p2().set_externally_hosted(entity);
        info!(
            "browser_platform: hosting {} for {entity:?} as {placement:?}, {appearance:?}",
            page.url
        );
        let now = self.clock.now();
        let (mut views, mut renderer, _) = self.state.p1();
        renderer.install_page(&mut views, entity, surface, now, self.proxy.as_deref());
        self.commands.entity(entity).insert((
            webview_state,
            HostedSurface {
                placement,
                page,
                window: build.window_entity,
                url: build.url.clone(),
            },
            HostedSurfaceGeneration(generation),
            HostedPageLifecycle::default(),
            BinIpcEpoch(ipc_epoch),
            BinIpcSurfaceGeneration(generation),
            BinIpcNavigationRevision(navigation_revision),
        ));
        if let Ok(mut handoff) = self.state.p3().get_mut(entity) {
            handoff.baseline_navigation_revision = 0;
            handoff.navigation_started = true;
            handoff.started_at = elapsed;
        }
    }
}

fn resolve_wanted(
    mut open: SurfaceOpenContext,
    frame_queries: WindowFrameQueries,
    primary_windows: Query<Entity, With<PrimaryWindow>>,
    mut resolved: MessageWriter<ResolvedSurface>,
) {
    if open.scratch.discovery.wanted.is_empty() {
        return;
    }
    let primary_window = primary_windows.iter().next();
    let mut wanted = std::mem::take(&mut open.scratch.discovery.wanted);
    for (entity, registration, _, claim_changed) in wanted.drain(..) {
        let Some(window_entity) = open.host_window(entity).or(primary_window) else {
            open.scratch.discovery.retry(entity);
            open.report_waiting("page has no host window entity");
            continue;
        };
        let page = open.catalog.page(registration.id);
        let (mut surface, is_warm_spare) = {
            let entities = open.state.p0();
            let Ok(candidate) = entities.get(entity) else {
                continue;
            };
            let surface = ResolvedSurface {
                entity,
                registration,
                window_entity,
                current: candidate.get::<HostedSurface>().cloned(),
                reactivating: candidate
                    .get::<SurfaceHandoff>()
                    .is_some_and(|h| !h.navigation_started),
                baseline_navigation_revision: candidate
                    .get::<HostedPageLifecycle>()
                    .map(|lifecycle| lifecycle.navigation_revision)
                    .unwrap_or_default(),
                instance_changed: claim_changed
                    || (registration.instance_reactive
                        && registration
                            .instance_component
                            .and_then(|component| candidate.get_change_ticks_by_id(component))
                            .is_some_and(|ticks| {
                                ticks.is_changed(open.ticks.last_run(), open.ticks.this_run())
                            })),
                url: candidate
                    .get::<PageMetadata>()
                    .map(|metadata| metadata.url.clone())
                    .unwrap_or_else(|| page.url.to_string()),
                blocked: candidate.contains::<SurfaceBlocked>()
                    || candidate.contains::<vmux_ecs::PageTransition>(),
                has_surface: false,
            };
            (surface, candidate.contains::<WarmPageSpare>())
        };
        surface.has_surface = open.state.p1().0.active.contains_key(&entity);
        let page_active = matches!(
            frame_queries.presentation(entity),
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        if !surface.has_surface
            && registration.placement == PagePlacement::Pane
            && !page_active
            && !is_warm_spare
        {
            continue;
        }
        resolved.write(surface);
    }
    open.scratch.discovery.wanted = wanted;
}

fn reuse_or_queue_wanted(
    mut open: SurfaceOpenContext,
    mut resolved: PopulatedMessageReader<ResolvedSurface>,
    mut pending: MessageWriter<PendingSurfaceBuild>,
) {
    let now = Duration::from_secs_f64(open.time.elapsed_secs_f64());
    for item in resolved.read() {
        let entity = item.entity;
        let registration = item.registration;
        let page = open.catalog.page(registration.id);
        let placement = registration.placement;
        let reusable = item
            .current
            .as_ref()
            .filter(|current| current.window == item.window_entity && item.has_surface)
            .and_then(|current| {
                let same_page = std::ptr::eq(current.page, page);
                let same_document = !same_page
                    && current.page.transparent == page.transparent
                    && current.page.document_url() == page.document_url();
                (same_page || same_document).then_some((current, same_page, same_document))
            });
        let Some((current, same_page, same_document)) = reusable else {
            pending.write(PendingSurfaceBuild::from(item));
            continue;
        };
        let url = item.url.as_str();
        let route_changed = current.url != url;
        let placement_changed = current.placement != placement;
        let fragment_only =
            same_page && route_changed && current.url.split('#').next() == url.split('#').next();
        if fragment_only && !item.reactivating && !item.instance_changed {
            open.state
                .p1()
                .0
                .active
                .get(&entity)
                .expect("the page was just found")
                .set_url(url);
        } else if same_document || route_changed || item.reactivating || item.instance_changed {
            let instance = {
                let entities = open.state.p0();
                let Ok(candidate) = entities.get(entity) else {
                    continue;
                };
                let mut instance = open.catalog.instance(registration.id, candidate);
                if let Some(overlays) = &open.overlays {
                    instance = instance.with_context((*overlays).clone());
                }
                instance
            };
            let remounted = {
                let (views, _, mut webview_states) = open.state.p1();
                let surface = views.active.get(&entity).expect("the page was just found");
                let Ok((mut route, mut interactive)) = webview_states.get_mut(entity) else {
                    continue;
                };
                if item.blocked {
                    *interactive = interactive.with_interactive(false);
                }
                let ipc_epoch = interactive.ipc_epoch;
                let remounted = surface.navigate(&mut route, page, url, instance);
                open.commands.entity(entity).insert((
                    BinIpcNavigationRevision(surface.navigation_revision()),
                    BinIpcEpoch(ipc_epoch),
                ));
                remounted
            };
            if remounted {
                open.commands.entity(entity).remove::<PageReady>();
            }
            if same_page {
                info!("browser_platform: updated {entity:?} within {}", page.url);
            } else {
                info!("browser_platform: navigated {entity:?} to {}", page.url);
            }
            if item.reactivating
                && let Ok(mut handoff) = open.state.p3().get_mut(entity)
            {
                handoff.baseline_navigation_revision = item.baseline_navigation_revision;
                handoff.navigation_started = true;
                handoff.started_at = now;
            }
        }
        if same_document || route_changed || placement_changed || item.instance_changed {
            open.commands.entity(entity).insert(HostedSurface {
                placement,
                page,
                window: item.window_entity,
                url: url.to_string(),
            });
        }
    }
}

fn build_wanted(
    mut open: SurfaceOpenContext,
    embedder: PageEmbedderSources,
    appearance: Single<&ResolvedColorScheme>,
    mut pending: PopulatedMessageReader<PendingSurfaceBuild>,
) {
    let embedder = match embedder.load(open.proxy.as_deref()) {
        Ok(embedder) => embedder,
        Err(reason) => {
            for build in pending.read() {
                open.scratch.discovery.retry(build.entity);
            }
            open.report_waiting(reason);
            return;
        }
    };
    let appearance = PageRenderer::appearance(appearance.0);
    let elapsed = Duration::from_secs_f64(open.time.elapsed_secs_f64());
    let bounds = wry::Rect {
        position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(),
        size: wry::dpi::LogicalSize::new(1.0, 1.0).into(),
    };
    for build in pending.read() {
        let entity = build.entity;
        let registration = build.registration;
        let window_entity = build.window_entity;
        let page = open.catalog.page(registration.id);
        let instance = {
            let entities = open.state.p0();
            let Ok(candidate) = entities.get(entity) else {
                continue;
            };
            let mut instance = open.catalog.instance(registration.id, candidate);
            if let Some(overlays) = &open.overlays {
                instance = instance.with_context((*overlays).clone());
            }
            instance
        };
        open.scratch.generations = open.scratch.generations.wrapping_add(1).max(1);
        let generation = open.scratch.generations;
        let built = {
            let (views, _, _) = open.state.p1();
            WINIT_WINDOWS.with(|winit_windows| {
                let winit_windows = winit_windows.borrow();
                let window = winit_windows.get_window(window_entity)?;
                Some(
                    WryWebViewBuilder {
                        page,
                        bounds,
                        embed: embedder.embed(entity, &build.url, generation),
                        instance,
                        appearance,
                        interactive: !build.blocked,
                    }
                    .build(&**window, &views.context),
                )
            })
        };
        match built {
            None => {
                open.scratch.discovery.retry(entity);
                open.report_waiting("primary window has no winit window yet");
            }
            Some(Ok((surface, webview_state))) => {
                open.install_built_surface(
                    build,
                    generation,
                    surface,
                    webview_state,
                    appearance,
                    elapsed,
                );
            }
            Some(Err(error)) => {
                error!(
                    "browser_platform: build_as_child failed for {}: {error}",
                    page.url
                );
                open.commands.entity(entity).insert(SurfaceHandoffFailed);
            }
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
    let released = std::mem::take(&mut scratch.discovery.released);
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
