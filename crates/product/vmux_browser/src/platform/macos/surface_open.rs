use std::time::Duration;

use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::winit::{EventLoopProxyWrapper, WINIT_WINDOWS};
use bevy_cef::core::prelude::{
    BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers,
};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::Clock;
use vmux_ecs::{PageMetadata, ResolvedColorScheme};
use vmux_layout::presentation::Layer as PresentationLayer;
use vmux_page::{
    Appearance, PageInteractiveState, PageNavigationCommitted, PagePlacement, PageRegistration,
    PageRegistrationOps, PageRouteState, PageSurfaceAppearance, PlatformWebView, WryWebViewBuilder,
    WryWebViews,
};

use super::MacosUpdateSet;
use super::embedder::{PageEmbedder, PageEmbedderSources};
use super::presentation::Placement;
use super::renderer::{PageRenderer, PageSurfaceLifecycle};
use crate::HostedPageLifecycle;
use crate::native_focus::{HostedSurface, HostedSurfaceGeneration};
use crate::page_discovery::{OpenScratch, PageClaims, WaitingReport};
use crate::present::WindowFrameQueries;

type ReplacedSurfaceComponents = (
    HostedSurface,
    HostedSurfaceGeneration,
    HostedPageLifecycle,
    BinIpcEpoch,
    BinIpcSurfaceGeneration,
    BinIpcNavigationRevision,
    PageReady,
    vmux_layout::hosted_page::SurfacePaintReady,
    vmux_layout::hosted_page::SurfacePresentationReady,
    vmux_layout::hosted_page::SurfaceTransitionReady,
);

struct InspectedSurface {
    window_entity: Entity,
    current: Option<HostedSurface>,
    reactivating: bool,
    baseline_navigation_revision: u64,
    instance_changed: bool,
    url: String,
    blocked: bool,
    is_warm_spare: bool,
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

pub(super) struct SurfaceOpenPlugin;

impl Plugin for SurfaceOpenPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Clock>()
            .add_message::<PendingSurfaceBuild>()
            .add_systems(
                Update,
                retire_released_surfaces.in_set(MacosUpdateSet::Retire),
            )
            .add_systems(
                Update,
                (
                    resolve_wanted,
                    build_wanted,
                    bevy::ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(MacosUpdateSet::Open),
            );
    }
}

#[derive(bevy::ecs::system::SystemParam)]
struct SurfaceOpenContext<'w, 's> {
    state: ParamSet<
        'w,
        's,
        (
            PageClaims<'w, 's>,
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
            Query<'w, 's, &'static mut vmux_layout::hosted_page::SurfaceHandoff>,
        ),
    >,
    proxy: Option<Res<'w, EventLoopProxyWrapper>>,
    time: Res<'w, Time>,
    clock: Res<'w, Clock>,
    scratch: ResMut<'w, OpenScratch>,
    commands: Commands<'w, 's>,
}

trait SurfaceOpener {
    fn inspect_wanted(
        &mut self,
        entity: Entity,
        registration: PageRegistration,
        primary_window: Option<Entity>,
        claim_changed: bool,
    ) -> Option<InspectedSurface>;

    fn reuse_hosted(
        &mut self,
        entity: Entity,
        registration: PageRegistration,
        inspected: &InspectedSurface,
        has_surface: bool,
    ) -> bool;

    fn build_hosted(
        &mut self,
        embedder: &PageEmbedder,
        build: PendingSurfaceBuild,
        appearance: Appearance,
    );
}

impl SurfaceOpener for SurfaceOpenContext<'_, '_> {
    fn inspect_wanted(
        &mut self,
        entity: Entity,
        registration: PageRegistration,
        primary_window: Option<Entity>,
        claim_changed: bool,
    ) -> Option<InspectedSurface> {
        let page = registration.page;
        let entities = self.state.p0();
        let Some(window_entity) = entities.host_window(entity).or(primary_window) else {
            self.scratch.discovery.retry(entity);
            self.scratch
                .report_waiting("page has no host window entity");
            return None;
        };
        let candidate = entities.get(entity).ok()?;
        let reactivating = candidate
            .get::<vmux_layout::hosted_page::SurfaceHandoff>()
            .is_some_and(|h| !h.navigation_started);
        let baseline_navigation_revision = candidate
            .get::<HostedPageLifecycle>()
            .map(|lifecycle| lifecycle.navigation_revision)
            .unwrap_or_default();
        let instance_changed =
            claim_changed || PageRegistrationOps(registration).instance_changed(candidate);
        let url = candidate
            .get::<PageMetadata>()
            .map(|metadata| metadata.url.clone())
            .unwrap_or_else(|| page.url.to_string());
        let blocked = candidate.contains::<vmux_layout::hosted_page::SurfaceBlocked>()
            || candidate.contains::<vmux_ecs::PageTransition>();
        let is_warm_spare = candidate.contains::<vmux_layout::warm_page::WarmPageSpare>();
        Some(InspectedSurface {
            window_entity,
            current: candidate.get::<HostedSurface>().cloned(),
            reactivating,
            baseline_navigation_revision,
            instance_changed,
            url,
            blocked,
            is_warm_spare,
        })
    }

    fn reuse_hosted(
        &mut self,
        entity: Entity,
        registration: PageRegistration,
        inspected: &InspectedSurface,
        has_surface: bool,
    ) -> bool {
        let now = Duration::from_secs_f64(self.time.elapsed_secs_f64());
        let page = registration.page;
        let placement = registration.placement;
        let Some(current) = inspected
            .current
            .as_ref()
            .filter(|current| current.window == inspected.window_entity && has_surface)
        else {
            return false;
        };
        let same_page = std::ptr::eq(current.page, page);
        let same_document = !same_page
            && current.page.transparent == page.transparent
            && current.page.document_url() == page.document_url();
        if !same_page && !same_document {
            return false;
        }
        let url = inspected.url.as_str();
        let route_changed = current.url != url;
        let placement_changed = current.placement != placement;
        let fragment_only =
            same_page && route_changed && current.url.split('#').next() == url.split('#').next();
        if fragment_only && !inspected.reactivating && !inspected.instance_changed {
            self.state
                .p1()
                .0
                .active
                .get(&entity)
                .expect("the page was just found")
                .set_url(url);
        } else if same_document
            || route_changed
            || inspected.reactivating
            || inspected.instance_changed
        {
            let instance = {
                let entities = self.state.p0();
                let Ok(candidate) = entities.get(entity) else {
                    return true;
                };
                PageRegistrationOps(registration).instance(candidate)
            };
            let remounted = {
                let (views, _, mut webview_states) = self.state.p1();
                let surface = views.active.get(&entity).expect("the page was just found");
                let Ok((mut route, mut interactive)) = webview_states.get_mut(entity) else {
                    return true;
                };
                if inspected.blocked {
                    *interactive = interactive.with_interactive(false);
                }
                let ipc_epoch = interactive.ipc_epoch;
                let remounted = surface.navigate(&mut route, page, url, instance);
                self.commands.entity(entity).insert((
                    BinIpcNavigationRevision(surface.navigation_revision()),
                    BinIpcEpoch(ipc_epoch),
                ));
                remounted
            };
            if remounted {
                self.commands.entity(entity).remove::<PageReady>();
            }
            if same_page {
                info!("browser_platform: updated {entity:?} within {}", page.url);
            } else {
                info!("browser_platform: navigated {entity:?} to {}", page.url);
            }
            if inspected.reactivating
                && let Ok(mut handoff) = self.state.p3().get_mut(entity)
            {
                handoff.baseline_navigation_revision = inspected.baseline_navigation_revision;
                handoff.navigation_started = true;
                handoff.started_at = now;
            }
        }
        if same_document || route_changed || placement_changed || inspected.instance_changed {
            self.commands.entity(entity).insert(HostedSurface {
                placement,
                page,
                window: inspected.window_entity,
                url: url.to_string(),
            });
        }
        true
    }

    fn build_hosted(
        &mut self,
        embedder: &PageEmbedder,
        build: PendingSurfaceBuild,
        appearance: Appearance,
    ) {
        let elapsed = Duration::from_secs_f64(self.time.elapsed_secs_f64());
        let entity = build.entity;
        let registration = build.registration;
        let window_entity = build.window_entity;
        let page = registration.page;
        let placement = registration.placement;
        let bounds = wry::Rect {
            position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(),
            size: wry::dpi::LogicalSize::new(1.0, 1.0).into(),
        };
        let instance = {
            let entities = self.state.p0();
            let Ok(candidate) = entities.get(entity) else {
                return;
            };
            PageRegistrationOps(registration).instance(candidate)
        };
        self.scratch.generations = self.scratch.generations.wrapping_add(1).max(1);
        let generation = self.scratch.generations;
        let built = {
            let (views, _, _) = self.state.p1();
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
                self.scratch.discovery.retry(entity);
                self.scratch
                    .report_waiting("primary window has no winit window yet");
            }
            Some(Ok((surface, mut webview_state))) => {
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
                        window: window_entity,
                        url: build.url,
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
            Some(Err(error)) => {
                error!(
                    "browser_platform: build_as_child failed for {}: {error}",
                    page.url
                );
                self.commands
                    .entity(entity)
                    .insert(vmux_layout::hosted_page::SurfaceHandoffFailed);
            }
        }
    }
}

fn resolve_wanted(
    mut open: SurfaceOpenContext,
    frame_queries: WindowFrameQueries,
    primary_windows: Query<Entity, With<PrimaryWindow>>,
    mut pending: MessageWriter<PendingSurfaceBuild>,
) {
    if open.scratch.discovery.wanted.is_empty() {
        return;
    }
    let primary_window = primary_windows.iter().next();
    let mut wanted = std::mem::take(&mut open.scratch.discovery.wanted);
    for (entity, registration, _, claim_changed) in wanted.drain(..) {
        let Some(inspected) =
            open.inspect_wanted(entity, registration, primary_window, claim_changed)
        else {
            continue;
        };
        let has_surface = open.state.p1().0.active.contains_key(&entity);
        let page_active = matches!(
            frame_queries.presentation(entity),
            PresentationLayer::Current | PresentationLayer::Incoming
        );
        if !has_surface
            && registration.placement == PagePlacement::Pane
            && !page_active
            && !inspected.is_warm_spare
        {
            continue;
        }
        if open.reuse_hosted(entity, registration, &inspected, has_surface) {
            continue;
        }
        pending.write(PendingSurfaceBuild {
            entity,
            registration,
            window_entity: inspected.window_entity,
            replacing: inspected.current.is_some(),
            url: inspected.url,
            blocked: inspected.blocked,
        });
    }
    open.scratch.discovery.wanted = wanted;
}

fn build_wanted(
    mut open: SurfaceOpenContext,
    embedder: PageEmbedderSources,
    appearance: Single<&ResolvedColorScheme>,
    mut pending: MessageReader<PendingSurfaceBuild>,
) {
    if pending.is_empty() {
        return;
    }
    let embedder = match embedder.load(open.proxy.as_deref()) {
        Ok(embedder) => embedder,
        Err(reason) => {
            for build in pending.read() {
                open.scratch.discovery.retry(build.entity);
            }
            open.scratch.report_waiting(reason);
            return;
        }
    };
    let appearance = PageRenderer::appearance(appearance.0);
    for build in pending.read() {
        open.build_hosted(&embedder, build.clone(), appearance);
    }
}

fn retire_released_surfaces(
    mut views: NonSendMut<WryWebViews>,
    mut renderer: NonSendMut<PageRenderer>,
    mut browsers: NonSendMut<Browsers>,
    clock: Res<Clock>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut scratch: ResMut<OpenScratch>,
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
