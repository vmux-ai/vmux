use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use bevy::winit::{EventLoopProxyWrapper, WINIT_WINDOWS};
use bevy_cef::prelude::BinIpcEventRawSender;
use bevy_cef_core::prelude::{
    BinIpcEpoch, BinIpcNavigationRevision, BinIpcSurfaceGeneration, Browsers, Requester,
};
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PageReady;
use vmux_page::{Appearance, PagePlacement, PageRegistration, WebView};
use vmux_setting::ResolvedColorScheme;

use super::MacosUpdateSet;
use super::embedder::PageEmbedder;
use super::presentation::Placement;
use super::renderer::PageRenderer;
use crate::native_focus::{HostedSurface, HostedSurfaceGeneration};
use crate::page_discovery::{OpenScratch, PageClaims};
use crate::page_mailbox::{PageLifecycleSender, PageMetadataSender};
use crate::present::WindowFrameQueries;

pub(super) struct SurfaceOpenPlugin;

impl Plugin for SurfaceOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            retire_released_surfaces.in_set(MacosUpdateSet::Retire),
        )
        .add_systems(
            Update,
            (open_wanted, bevy::ecs::schedule::ApplyDeferred)
                .chain()
                .in_set(MacosUpdateSet::Open),
        );
    }
}

fn open_wanted(
    mut state: ParamSet<(
        PageClaims,
        NonSendMut<PageRenderer>,
        NonSendMut<Browsers>,
        Query<&mut vmux_layout::hosted_page::SurfaceHandoff>,
    )>,
    requester: Option<Res<Requester>>,
    bin_ipc: Option<Res<BinIpcEventRawSender>>,
    frame_queries: WindowFrameQueries,
    primary_windows: Query<Entity, With<PrimaryWindow>>,
    metadata_sender: Query<&PageMetadataSender>,
    lifecycle_sender: Query<&PageLifecycleSender>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    appearance: Single<&ResolvedColorScheme>,
    time: Res<Time>,
    mut scratch: ResMut<OpenScratch>,
    mut commands: Commands,
) {
    if scratch.discovery.wanted.is_empty() {
        return;
    }
    let primary_window = primary_windows.iter().next();
    let embedder = match PageEmbedder::load(
        requester.as_deref(),
        bin_ipc.as_deref(),
        metadata_sender.single().ok(),
        lifecycle_sender.single().ok(),
        proxy.as_deref(),
    ) {
        Ok(embedder) => embedder,
        Err(reason) => {
            scratch.discovery.retry_wanted();
            scratch.report_waiting(reason);
            return;
        }
    };
    let appearance = PageRenderer::appearance(appearance.0);
    let mut wanted = std::mem::take(&mut scratch.discovery.wanted);
    for (entity, registration, _, claim_changed) in wanted.drain(..) {
        let placement = registration.placement();
        let Some((
            window_entity,
            current,
            reactivating,
            baseline_navigation_revision,
            instance_changed,
            url,
            blocked,
            is_warm_spare,
        )) = inspect_wanted_surface(
            &state.p0(),
            entity,
            registration,
            primary_window,
            claim_changed,
            &mut scratch,
        )
        else {
            continue;
        };
        let has_surface = state.p1().active.contains_key(&entity);
        if !has_surface
            && placement == PagePlacement::Pane
            && !frame_queries.page_is_active(entity)
            && !is_warm_spare
        {
            continue;
        }
        if reuse_hosted_surface(
            &mut state,
            entity,
            registration,
            window_entity,
            current.as_ref(),
            has_surface,
            reactivating,
            instance_changed,
            baseline_navigation_revision,
            &url,
            blocked,
            time.elapsed(),
            &mut commands,
        ) {
            continue;
        }
        build_hosted_surface(
            &mut state,
            &mut scratch,
            &embedder,
            entity,
            registration,
            window_entity,
            current.is_some(),
            url,
            blocked,
            appearance,
            proxy.as_deref(),
            time.elapsed(),
            &mut commands,
        );
    }
    scratch.discovery.wanted = wanted;
}

fn inspect_wanted_surface(
    entities: &PageClaims,
    entity: Entity,
    registration: PageRegistration,
    primary_window: Option<Entity>,
    claim_changed: bool,
    scratch: &mut OpenScratch,
) -> Option<(
    Entity,
    Option<HostedSurface>,
    bool,
    u64,
    bool,
    String,
    bool,
    bool,
)> {
    let page = registration.page();
    let Some(window_entity) = entities.host_window(entity).or(primary_window) else {
        scratch.discovery.retry(entity);
        scratch.report_waiting("page has no host window entity");
        return None;
    };
    let candidate = entities.get(entity).ok()?;
    let reactivating = candidate
        .get::<vmux_layout::hosted_page::SurfaceHandoff>()
        .is_some_and(|handoff| !handoff.navigation_started());
    let baseline_navigation_revision = candidate
        .get::<crate::HostedPageLifecycle>()
        .map(|lifecycle| lifecycle.navigation_revision)
        .unwrap_or_default();
    let instance_changed = claim_changed || registration.instance_changed(candidate);
    let url = candidate
        .get::<PageMetadata>()
        .map(|metadata| metadata.url.clone())
        .unwrap_or_else(|| page.url.to_string());
    let blocked = candidate.contains::<vmux_layout::hosted_page::SurfaceBlocked>()
        || candidate.contains::<vmux_ecs::PageTransition>();
    let is_warm_spare = candidate.contains::<vmux_layout::warm_page::WarmPageSpare>();
    Some((
        window_entity,
        candidate.get::<HostedSurface>().cloned(),
        reactivating,
        baseline_navigation_revision,
        instance_changed,
        url,
        blocked,
        is_warm_spare,
    ))
}

#[allow(clippy::too_many_arguments)]
fn reuse_hosted_surface(
    state: &mut ParamSet<(
        PageClaims,
        NonSendMut<PageRenderer>,
        NonSendMut<Browsers>,
        Query<&mut vmux_layout::hosted_page::SurfaceHandoff>,
    )>,
    entity: Entity,
    registration: PageRegistration,
    window_entity: Entity,
    current: Option<&HostedSurface>,
    has_surface: bool,
    reactivating: bool,
    instance_changed: bool,
    baseline_navigation_revision: u64,
    url: &str,
    blocked: bool,
    now: std::time::Duration,
    commands: &mut Commands,
) -> bool {
    let page = registration.page();
    let placement = registration.placement();
    let Some(current) = current.filter(|current| current.window == window_entity && has_surface)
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
    let route_changed = current.url != url;
    let placement_changed = current.placement != placement;
    let fragment_only =
        same_page && route_changed && current.url.split('#').next() == url.split('#').next();
    if fragment_only && !reactivating && !instance_changed {
        state
            .p1()
            .active
            .get(&entity)
            .expect("the page was just found")
            .set_url(url);
    } else if same_document || route_changed || reactivating || instance_changed {
        let instance = {
            let entities = state.p0();
            let Ok(candidate) = entities.get(entity) else {
                return true;
            };
            registration.instance(candidate)
        };
        let remounted = {
            let renderer = state.p1();
            let surface = renderer
                .active
                .get(&entity)
                .expect("the page was just found");
            let ipc_epoch = if blocked {
                surface.set_interactive(false)
            } else {
                surface.ipc_epoch()
            };
            let remounted = surface.navigate(page, url, instance);
            commands.entity(entity).insert((
                BinIpcNavigationRevision(surface.navigation_revision()),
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
        if reactivating && let Ok(mut handoff) = state.p3().get_mut(entity) {
            handoff.begin_navigation(baseline_navigation_revision, now);
        }
    }
    if same_document || route_changed || placement_changed || instance_changed {
        commands.entity(entity).insert(HostedSurface {
            placement,
            page,
            window: window_entity,
            url: url.to_string(),
        });
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn build_hosted_surface(
    state: &mut ParamSet<(
        PageClaims,
        NonSendMut<PageRenderer>,
        NonSendMut<Browsers>,
        Query<&mut vmux_layout::hosted_page::SurfaceHandoff>,
    )>,
    scratch: &mut OpenScratch,
    embedder: &PageEmbedder,
    entity: Entity,
    registration: PageRegistration,
    window_entity: Entity,
    replacing: bool,
    url: String,
    blocked: bool,
    appearance: Appearance,
    proxy: Option<&EventLoopProxyWrapper>,
    now: std::time::Duration,
    commands: &mut Commands,
) {
    let page = registration.page();
    let placement = registration.placement();
    let bounds = wry::Rect {
        position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(),
        size: wry::dpi::LogicalSize::new(1.0, 1.0).into(),
    };
    let instance = {
        let entities = state.p0();
        let Ok(candidate) = entities.get(entity) else {
            return;
        };
        registration.instance(candidate)
    };
    scratch.generations = scratch.generations.wrapping_add(1).max(1);
    let generation = scratch.generations;
    let built = WINIT_WINDOWS.with(|winit_windows| {
        let winit_windows = winit_windows.borrow();
        let window = winit_windows.get_window(window_entity)?;
        Some(WebView::build(
            page,
            &**window,
            bounds,
            embedder.embed(entity, &url, generation),
            instance,
            appearance,
            !blocked,
        ))
    });
    match built {
        None => {
            scratch.discovery.retry(entity);
            scratch.report_waiting("primary window has no winit window yet");
        }
        Some(Ok(surface)) => {
            if replacing {
                commands.entity(entity).remove::<(
                    HostedSurface,
                    HostedSurfaceGeneration,
                    crate::HostedPageLifecycle,
                    BinIpcEpoch,
                    BinIpcSurfaceGeneration,
                    BinIpcNavigationRevision,
                    PageReady,
                    vmux_layout::hosted_page::SurfacePaintReady,
                    vmux_layout::hosted_page::SurfacePresentationReady,
                    vmux_layout::hosted_page::SurfaceTransitionReady,
                )>();
            }
            let ipc_epoch = if blocked {
                surface.set_interactive(false)
            } else {
                surface.ipc_epoch()
            };
            let navigation_revision = surface.navigation_revision();
            if Placement::paints_in_front(placement) {
                surface.raise_above_layers();
            }
            state.p2().set_externally_hosted(entity);
            info!(
                "browser_platform: hosting {} for {entity:?} as {placement:?}, {appearance:?}",
                page.url
            );
            super::renderer::install_page(
                &mut state.p1(),
                entity,
                surface,
                std::time::Instant::now(),
                proxy,
            );
            commands.entity(entity).insert((
                HostedSurface {
                    placement,
                    page,
                    window: window_entity,
                    url,
                },
                HostedSurfaceGeneration(generation),
                crate::HostedPageLifecycle::default(),
                BinIpcEpoch(ipc_epoch),
                BinIpcSurfaceGeneration(generation),
                BinIpcNavigationRevision(navigation_revision),
            ));
            if let Ok(mut handoff) = state.p3().get_mut(entity) {
                handoff.begin_navigation(0, now);
            }
        }
        Some(Err(error)) => {
            error!(
                "browser_platform: build_as_child failed for {}: {error}",
                page.url
            );
            commands
                .entity(entity)
                .insert(vmux_layout::hosted_page::SurfaceHandoffFailed);
        }
    }
}

fn retire_released_surfaces(
    mut renderer: NonSendMut<PageRenderer>,
    mut browsers: NonSendMut<Browsers>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut scratch: ResMut<OpenScratch>,
    mut commands: Commands,
) {
    let released = std::mem::take(&mut scratch.discovery.released);
    if released.is_empty() {
        return;
    }
    let now = std::time::Instant::now();
    for entity in &released {
        super::renderer::retire_page(&mut renderer, *entity, now, proxy.as_deref());
        browsers.unset_externally_hosted(*entity);
    }
    for entity in released {
        scratch.active_waiting.remove(&entity);
        commands.entity(entity).try_remove::<(
            HostedSurface,
            HostedSurfaceGeneration,
            crate::HostedPageLifecycle,
            BinIpcEpoch,
            BinIpcSurfaceGeneration,
            BinIpcNavigationRevision,
            PageReady,
            vmux_layout::hosted_page::SurfacePaintReady,
            vmux_layout::hosted_page::SurfacePresentationReady,
            vmux_layout::hosted_page::SurfaceTransitionReady,
        )>();
    }
}
