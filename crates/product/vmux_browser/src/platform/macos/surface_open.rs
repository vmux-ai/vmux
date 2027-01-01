use std::mem;
use std::ptr;
use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_ecs::resource::IsResource;
use bevy_ecs::system::SystemChangeTick;
use bevy_ecs::world::EntityRef;
use bevy_log::prelude::*;
use bevy_time::prelude::*;
use bevy_window::PrimaryWindow;
use bevy_winit::WINIT_WINDOWS;
use vmux_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration};
use vmux_cef::prelude::HostWindow;
use vmux_contract::layout::surface::{
    SurfaceBlocked, SurfaceHandoff, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady, WarmPageSpare,
};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_contract::{ResolvedColorScheme, ResolvedScheme};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::Clock;
use vmux_ecs::{PageMetadata, PageTransition};
use vmux_page::{
    Appearance, BuiltWebView, CatalogPage, Instance, InstanceContext, LayoutOverlayRenderers,
    PageCatalog, PageInteractiveState, PagePlacement, PageRegistration, PageRouteState,
    WebViewNavigation, WryWebView, WryWebViewBuilder, WryWebViewState, WryWebViews,
};
use wry::dpi::{LogicalPosition, LogicalSize};

use super::MacosUpdateSet;
use super::embedder::{BuiltEmbedding, ReadyPageEmbedder};
use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::page_discovery::OpenScratch;
use crate::HostedPageLifecycle;
use crate::present::WindowFrameQueries;

mod embedder;
mod install;

pub(super) type ReplacedSurfaceComponents = (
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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SurfaceOpenPhase {
    Embedder,
    Resolve,
    Reuse,
    Build,
    Install,
    Handoff,
}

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
pub(super) struct PendingSurfaceBuild {
    pub(super) entity: Entity,
    pub(super) registration: PageRegistration,
    pub(super) window_entity: Entity,
    pub(super) replacing: bool,
    pub(super) url: String,
    pub(super) blocked: bool,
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

pub(super) struct BuiltSurface {
    pub(super) build: PendingSurfaceBuild,
    pub(super) generation: u64,
    pub(super) surface: WryWebView,
    pub(super) webview_state: WryWebViewState,
    pub(super) appearance: Appearance,
}

#[derive(Default)]
pub(super) struct BuiltSurfaceQueue {
    pub(super) built: Vec<BuiltSurface>,
    pub(super) failed: Vec<Entity>,
}

#[derive(Message, Clone, Copy)]
pub(super) struct InstalledSurface(pub(super) Entity);

pub(super) struct SurfaceOpenPlugin;

impl Plugin for SurfaceOpenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .init_non_send::<PageCatalog>()
            .init_non_send::<BuiltSurfaceQueue>()
            .add_message::<ResolvedSurface>()
            .add_message::<PendingSurfaceBuild>()
            .add_message::<InstalledSurface>()
            .configure_sets(
                Update,
                (
                    SurfaceOpenPhase::Embedder,
                    SurfaceOpenPhase::Resolve,
                    SurfaceOpenPhase::Reuse,
                    SurfaceOpenPhase::Build,
                    SurfaceOpenPhase::Install,
                    SurfaceOpenPhase::Handoff,
                )
                    .chain()
                    .in_set(MacosUpdateSet::Open),
            )
            .add_plugins((
                embedder::SurfaceEmbedderPlugin,
                install::SurfaceInstallPlugin,
            ))
            .add_systems(Update, resolve_wanted.in_set(SurfaceOpenPhase::Resolve))
            .add_systems(
                Update,
                reuse_or_queue_wanted.in_set(SurfaceOpenPhase::Reuse),
            )
            .add_systems(Update, build_wanted.in_set(SurfaceOpenPhase::Build));
        if app
            .world_mut()
            .query::<&ReadyPageEmbedder>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Ready page embedder"),
                ReadyPageEmbedder(Err(
                    "no CefRequestSender resource, the CEF custom scheme plugin has not built yet",
                )),
            ));
        }
    }
}

fn resolve_wanted(
    entities: Query<
        EntityRef,
        (
            Without<IsResource>,
            Without<OpenScratch>,
            Without<ReadyPageEmbedder>,
        ),
    >,
    views: NonSend<WryWebViews>,
    catalog: NonSend<PageCatalog>,
    ticks: SystemChangeTick,
    mut scratch: Single<&mut OpenScratch>,
    frame_queries: WindowFrameQueries,
    primary_windows: Query<Entity, With<PrimaryWindow>>,
    mut resolved: MessageWriter<ResolvedSurface>,
) {
    if scratch.discovery.wanted.is_empty() {
        return;
    }
    let primary_window = primary_windows.iter().next();
    let mut wanted = mem::take(&mut scratch.discovery.wanted);
    for (entity, registration, _, claim_changed) in wanted.drain(..) {
        let mut host_window = None;
        let mut current = entity;
        while let Ok(item) = entities.get(current) {
            if let Some(host) = item.get::<HostWindow>() {
                host_window = Some(host.0);
                break;
            }
            let Some(parent) = item.get::<ChildOf>().map(Relationship::get) else {
                break;
            };
            current = parent;
        }
        let Some(window_entity) = host_window.or(primary_window) else {
            scratch.discovery.claims.remove(&entity);
            scratch.discovery.retry.insert(entity);
            if !scratch.reported_waiting {
                scratch.reported_waiting = true;
                info!("browser_platform: waiting, page has no host window entity");
            }
            continue;
        };
        let page = CatalogPage::from((&*catalog, registration.id)).0;
        let Ok(candidate) = entities.get(entity) else {
            continue;
        };
        let is_warm_spare = candidate.contains::<WarmPageSpare>();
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
                        .is_some_and(|tick| tick.is_changed(ticks.last_run(), ticks.this_run()))),
            url: candidate
                .get::<PageMetadata>()
                .map(|metadata| metadata.url.clone())
                .unwrap_or_else(|| page.url.to_string()),
            blocked: candidate.contains::<SurfaceBlocked>()
                || candidate.contains::<PageTransition>(),
            has_surface: views.active.contains_key(&entity),
        };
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
    scratch.discovery.wanted = wanted;
}

fn reuse_or_queue_wanted(
    mut state: ParamSet<(
        Query<
            EntityRef,
            (
                Without<IsResource>,
                Without<OpenScratch>,
                Without<ReadyPageEmbedder>,
            ),
        >,
        (
            NonSendMut<WryWebViews>,
            Query<(&mut PageRouteState, &mut PageInteractiveState)>,
        ),
        Query<&mut SurfaceHandoff>,
    )>,
    catalog: NonSend<PageCatalog>,
    overlays: Option<NonSend<LayoutOverlayRenderers>>,
    time: Res<Time>,
    mut resolved: PopulatedMessageReader<ResolvedSurface>,
    mut pending: MessageWriter<PendingSurfaceBuild>,
    mut commands: Commands,
) {
    let now = Duration::from_secs_f64(time.elapsed_secs_f64());
    for item in resolved.read() {
        let entity = item.entity;
        let registration = item.registration;
        let page = CatalogPage::from((&*catalog, registration.id)).0;
        let placement = registration.placement;
        let reusable = item
            .current
            .as_ref()
            .filter(|current| current.window == item.window_entity && item.has_surface)
            .and_then(|current| {
                let same_page = ptr::eq(current.page, page);
                let same_document = !same_page
                    && current.page.transparent == page.transparent
                    && current.page.document_url.unwrap_or(current.page.url)
                        == page.document_url.unwrap_or(page.url);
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
            if let Some(surface) = state.p1().0.active.get(&entity)
                && let Some(on_page) = &surface.outbox.on_page
            {
                on_page(url);
            }
        } else if same_document || route_changed || item.reactivating || item.instance_changed {
            let instance = {
                let entities = state.p0();
                let Ok(candidate) = entities.get(entity) else {
                    continue;
                };
                let mut instance = Instance::from((&*catalog, registration.id, candidate));
                if let Some(overlays) = &overlays {
                    instance = Instance::from(InstanceContext(instance, (*overlays).clone()));
                }
                instance
            };
            let remounted = {
                let (views, mut webview_states) = state.p1();
                let Some(surface) = views.active.get(&entity) else {
                    continue;
                };
                let Ok((mut route, mut interactive)) = webview_states.get_mut(entity) else {
                    continue;
                };
                if item.blocked {
                    *interactive = PageInteractiveState::from((*interactive, false));
                }
                let ipc_epoch = interactive.ipc_epoch;
                let remounted =
                    WebViewNavigation::from((surface, &mut *route, page, url, instance)).0;
                commands.entity(entity).insert((
                    BinIpcNavigationRevision(u64::from(surface)),
                    BinIpcEpoch(ipc_epoch),
                ));
                remounted
            };
            if remounted {
                commands.entity(entity).remove::<PageReady>();
            }
            if same_page {
                info!("browser_platform: updated {entity:?} within {}", page.url);
            } else {
                info!("browser_platform: navigated {entity:?} to {}", page.url);
            }
            if item.reactivating
                && let Ok(mut handoff) = state.p2().get_mut(entity)
            {
                handoff.baseline_navigation_revision = item.baseline_navigation_revision;
                handoff.navigation_started = true;
                handoff.started_at = now;
            }
        }
        if same_document || route_changed || placement_changed || item.instance_changed {
            commands.entity(entity).insert(HostedSurface {
                placement,
                page,
                window: item.window_entity,
                url: url.to_string(),
            });
        }
    }
}

fn build_wanted(
    mut state: ParamSet<(
        Query<
            EntityRef,
            (
                Without<IsResource>,
                Without<OpenScratch>,
                Without<ReadyPageEmbedder>,
            ),
        >,
        NonSend<WryWebViews>,
        NonSendMut<BuiltSurfaceQueue>,
    )>,
    embedder: Single<&ReadyPageEmbedder>,
    catalog: NonSend<PageCatalog>,
    overlays: Option<NonSend<LayoutOverlayRenderers>>,
    appearance: Single<&ResolvedColorScheme>,
    mut scratch: Single<&mut OpenScratch>,
    mut pending: PopulatedMessageReader<PendingSurfaceBuild>,
) {
    let embedder = match &embedder.0 {
        Ok(embedder) => embedder,
        Err(reason) => {
            for build in pending.read() {
                scratch.discovery.claims.remove(&build.entity);
                scratch.discovery.retry.insert(build.entity);
            }
            if !scratch.reported_waiting {
                scratch.reported_waiting = true;
                info!("browser_platform: waiting, {reason}");
            }
            return;
        }
    };
    let appearance = match appearance.0 {
        ResolvedScheme::Light => Appearance::Light,
        ResolvedScheme::Dark => Appearance::Dark,
    };
    let bounds = wry::Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(1.0, 1.0).into(),
    };
    for build in pending.read() {
        let entity = build.entity;
        let registration = build.registration;
        let window_entity = build.window_entity;
        let page = CatalogPage::from((&*catalog, registration.id)).0;
        let instance = {
            let entities = state.p0();
            let Ok(candidate) = entities.get(entity) else {
                continue;
            };
            let mut instance = Instance::from((&*catalog, registration.id, candidate));
            if let Some(overlays) = &overlays {
                instance = Instance::from(InstanceContext(instance, (*overlays).clone()));
            }
            instance
        };
        scratch.generations = scratch.generations.wrapping_add(1).max(1);
        let generation = scratch.generations;
        let embed = BuiltEmbedding::from((embedder, entity, generation, build.url.clone())).0;
        let built = {
            let views = state.p1();
            WINIT_WINDOWS.with(|winit_windows| {
                let winit_windows = winit_windows.borrow();
                let window = winit_windows.get_window(window_entity)?;
                Some(BuiltWebView::try_from((
                    WryWebViewBuilder {
                        page,
                        bounds,
                        embed,
                        instance,
                        appearance,
                        interactive: !build.blocked,
                    },
                    &**window,
                    &views.context,
                )))
            })
        };
        match built {
            None => {
                scratch.discovery.claims.remove(&entity);
                scratch.discovery.retry.insert(entity);
                if !scratch.reported_waiting {
                    scratch.reported_waiting = true;
                    info!("browser_platform: waiting, primary window has no winit window yet");
                }
            }
            Some(Ok(BuiltWebView(surface, webview_state))) => {
                state.p2().built.push(BuiltSurface {
                    build: build.clone(),
                    generation,
                    surface,
                    webview_state,
                    appearance,
                });
            }
            Some(Err(error)) => {
                error!(
                    "browser_platform: build_as_child failed for {}: {error}",
                    page.url
                );
                state.p2().failed.push(entity);
            }
        }
    }
}
