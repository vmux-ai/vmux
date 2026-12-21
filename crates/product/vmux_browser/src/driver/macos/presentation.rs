use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::HostWindow;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::{Clock, ClockOps, Deadline, DeadlinePlugin};
use vmux_layout::LayoutCef;
use vmux_layout::hosted_page::SurfaceHandoffOps;
use vmux_layout::presentation::Layer as PresentationLayer;
use vmux_layout::settings::LayoutSettings;
use vmux_page::{PagePlacement, PlatformWebView, SiblingOrder, WryWebViews};

use super::renderer::PageRenderer;
use super::surface_state::{
    AppliedSurfacePresentation, SURFACE_SETTLE_RETRY_INTERVAL, SurfaceHistory, SurfacePresentation,
    SurfaceSettleDeadline,
};
use crate::host::LayoutPointerCapture;
use crate::native_focus::{HostedSurface, HostedSurfaceGeneration};
use crate::present::{AllCorners, FocusRing, PaneFrame, WindowFrameQueries};

pub(super) struct SurfacePresentationPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct NativeFinalizeSet;

impl Plugin for SurfacePresentationPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<DeadlinePlugin<SurfaceSettleDeadline>>() {
            app.add_plugins(DeadlinePlugin::<SurfaceSettleDeadline>::default());
        }
        app.add_message::<vmux_layout::presentation::NativeSurfaceReused>()
            .add_message::<vmux_layout::presentation::NativeSelectionCommitted>()
            .add_observer(confirm)
            .add_observer(retire_history::<HostedSurface>)
            .add_observer(retire_history::<HostedSurfaceGeneration>)
            .add_systems(
                PostUpdate,
                (
                    initialize,
                    collect,
                    place,
                    bevy::ecs::schedule::ApplyDeferred,
                )
                    .chain()
                    .in_set(vmux_layout::presentation::NativePresentationSet::Place)
                    .after(vmux_ecs::UiStateFlushSet)
                    .after(crate::BrowserSystemSet::SyncWindowedFrames),
            )
            .add_systems(
                PostUpdate,
                (initialize, place, bevy::ecs::schedule::ApplyDeferred)
                    .chain()
                    .in_set(vmux_layout::presentation::NativePresentationSet::Finalize)
                    .in_set(NativeFinalizeSet)
                    .run_if(on_message::<vmux_layout::presentation::NativeSelectionCommitted>),
            );
    }
}

#[derive(EntityEvent)]
pub(super) struct PresentationCompleted {
    #[event_target]
    pub(super) surface: Entity,
    pub(super) generation: u64,
    pub(super) presentation: SurfacePresentation,
    pub(super) pending: bool,
    pub(super) reusable: bool,
    pub(super) cached: bool,
}

type HostedPresentations<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut SurfaceHistory,
        Ref<'static, HostedSurface>,
        &'static HostedSurfaceGeneration,
        Option<&'static vmux_layout::hosted_page::SurfaceHandoff>,
        Option<&'static vmux_layout::page_slot::SurfaceOpacity>,
        Has<vmux_layout::hosted_page::SurfacePaintReady>,
        Has<PageReady>,
        Has<vmux_ecs::PagePresented>,
        Has<vmux_layout::hosted_page::SurfaceBlocked>,
        Has<vmux_ecs::PageTransition>,
        Has<vmux_layout::PendingWebviewReveal>,
    ),
    With<HostsPage>,
>;

#[derive(SystemParam)]
pub(super) struct Placement<'w, 's> {
    ready_spares: Query<'w, 's, (), (With<vmux_layout::warm_page::WarmPageSpare>, With<PageReady>)>,
    frames: Query<'w, 's, &'static PaneFrame>,
    rings: Query<'w, 's, &'static FocusRing>,
    corners: Query<'w, 's, &'static AllCorners>,
    windows: Query<'w, 's, &'static Window>,
    capturing: Query<'w, 's, &'static HostWindow, (With<LayoutCef>, LayoutPointerCapture)>,
    settings: Res<'w, LayoutSettings>,
    frame_queries: WindowFrameQueries<'w, 's>,
}

impl Placement<'_, '_> {
    fn presentation(
        &self,
        entity: Entity,
        page: &HostedSurface,
        handoff: Option<&vmux_layout::hosted_page::SurfaceHandoff>,
        opacity: Option<&vmux_layout::page_slot::SurfaceOpacity>,
        paint_ready: bool,
    ) -> SurfacePresentation {
        if self.ready_spares.contains(entity) {
            return SurfacePresentation::Hidden;
        }
        let window = self.windows.get(page.window).ok();
        let Some(frame) = self.frame(page.placement, entity, window) else {
            return SurfacePresentation::Hidden;
        };
        let all_corners = self.corners.get(entity).is_ok_and(|corners| corners.0);
        let ring = self.rings.get(entity).copied().unwrap_or_default();
        let capturing = self.capturing.iter().any(|host| host.0 == page.window);
        let pending = handoff.is_some_and(|h| !SurfaceHandoffOps(h).retain_visible());
        let opacity = if handoff.is_some_and(|h| SurfaceHandoffOps(h).requires_paint(paint_ready)) {
            0.0
        } else {
            match opacity {
                Some(opacity) => opacity.0,
                None if pending => 0.0,
                None => 1.0,
            }
        };
        SurfacePresentation::Visible {
            frame,
            radius: self.settings.radius as f64,
            opacity,
            all_corners,
            ring,
            order: Self::pointer_order(
                page.placement,
                capturing,
                pending,
                self.frame_queries.presentation(entity),
            ),
        }
    }

    pub(super) fn paints_in_front(placement: PagePlacement) -> bool {
        matches!(placement, PagePlacement::Layout | PagePlacement::Modal)
    }

    pub(super) fn pointer_order(
        placement: PagePlacement,
        capturing: bool,
        pending: bool,
        presentation: PresentationLayer,
    ) -> Option<SiblingOrder> {
        if capturing && placement == PagePlacement::Pane {
            return Some(SiblingOrder::Back);
        }
        match presentation {
            PresentationLayer::Retained => return Some(SiblingOrder::Front),
            PresentationLayer::Incoming => return Some(SiblingOrder::Back),
            PresentationLayer::Current | PresentationLayer::Hidden => {}
        }
        if pending {
            return Some(SiblingOrder::Front);
        }
        match placement {
            PagePlacement::Layout if !capturing => Some(SiblingOrder::Back),
            PagePlacement::Layout | PagePlacement::Modal => Some(SiblingOrder::Front),
            PagePlacement::Pane => Some(SiblingOrder::Front),
        }
    }

    fn frame(
        &self,
        placement: PagePlacement,
        entity: Entity,
        window: Option<&Window>,
    ) -> Option<PaneFrame> {
        match placement {
            PagePlacement::Layout => {
                let window = window?;
                Some(PaneFrame {
                    left: 0.0,
                    top: 0.0,
                    width: window.width(),
                    height: window.height(),
                })
            }
            PagePlacement::Pane | PagePlacement::Modal => self.frames.get(entity).ok().copied(),
        }
    }
}

fn initialize(
    surfaces: Query<
        Entity,
        (
            With<HostedSurface>,
            With<HostedSurfaceGeneration>,
            Without<SurfaceHistory>,
        ),
    >,
    mut commands: Commands,
) {
    for entity in &surfaces {
        commands.entity(entity).insert(SurfaceHistory::default());
    }
}

fn retire_history<T: Component>(removed: On<Remove<T>>, mut commands: Commands) {
    commands
        .entity(removed.event_target())
        .try_remove::<(SurfaceHistory, Deadline<SurfaceSettleDeadline>)>();
}

fn collect(
    views: Option<NonSendMut<WryWebViews>>,
    renderer: Option<NonSendMut<PageRenderer>>,
    all_hosted: Query<(), With<HostsPage>>,
    histories: Query<Entity, With<SurfaceHistory>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let (Some(mut views), Some(mut renderer)) = (views, renderer) else {
        return;
    };
    let now = std::time::Instant::now();
    let stale = views
        .active
        .keys()
        .filter(|entity| !all_hosted.contains(**entity))
        .copied()
        .collect::<Vec<_>>();
    let held = views.active.len();
    for entity in stale {
        super::renderer::PageRendererDriver::retire_page(
            &mut views,
            &mut renderer,
            entity,
            now,
            proxy.as_deref(),
        );
    }
    super::renderer::PageRendererDriver::collect_retired(&mut renderer, now, proxy.as_deref());
    for entity in &histories {
        if !views.active.contains_key(&entity) {
            commands.entity(entity).try_remove::<SurfaceHistory>();
        }
    }
    if views.active.len() != held
        && let Some(proxy) = proxy.as_ref()
    {
        let _ = proxy.send_event(WinitUserEvent::WakeUp);
    }
}

fn place(
    views: Option<NonSend<WryWebViews>>,
    mut hosted: HostedPresentations,
    lookup: Placement,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let Some(views) = views else {
        return;
    };
    let now = ClockOps(&clock).now();
    for (
        entity,
        mut history,
        page,
        generation,
        handoff,
        opacity,
        paint_ready,
        ready,
        presented,
        blocked,
        transitioning,
        revealing,
    ) in &mut hosted
    {
        let Some(surface) = views.active.get(&entity) else {
            continue;
        };
        let native = PlatformWebView(&surface.raw);
        let pending = handoff.is_some_and(|h| !SurfaceHandoffOps(h).retain_visible());
        let next = lookup.presentation(entity, &page, handoff, opacity, paint_ready);
        let reusable = ready
            && presented
            && handoff.is_none()
            && !blocked
            && !transitioning
            && !revealing
            && !views.replacements.contains_key(&entity);
        let cached = reusable
            && lookup.frame_queries.presentation(entity) == PresentationLayer::Incoming
            && history.cached.is_some_and(|cached| {
                cached.matches(
                    generation.0,
                    surface.navigation_revision(),
                    next,
                    native.bounds(),
                )
            });
        let previous = history.applied;
        let same = !page.is_changed()
            && super::surface_state::SurfaceHistoryOps(&history).matches(generation.0, next);
        let native_settled = match next {
            SurfacePresentation::Hidden => true,
            SurfacePresentation::Visible { opacity, .. } => {
                !pending || native.presentation_settled(opacity)
            }
        };
        let retain_visible = matches!(previous, Some(AppliedSurfacePresentation { generation: current, presentation: SurfacePresentation::Visible { .. }, .. }) if current == generation.0);
        let settled = if same && previous.is_some_and(|current| current.settled) && native_settled {
            true
        } else if same {
            next.settle(surface, retain_visible, pending)
        } else {
            next.apply(surface, retain_visible, pending)
        };
        super::surface_state::SurfaceHistoryMut(&mut history).record(generation.0, next, settled);
        if settled {
            history.attempt = None;
            commands
                .entity(entity)
                .try_remove::<Deadline<SurfaceSettleDeadline>>();
            commands.trigger(PresentationCompleted {
                surface: entity,
                generation: generation.0,
                presentation: next,
                pending,
                reusable,
                cached,
            });
            continue;
        }
        let mut target = commands.entity(entity);
        target.try_remove::<(
            vmux_layout::hosted_page::SurfacePresentationReady,
            vmux_layout::hosted_page::SurfaceTransitionReady,
        )>();
        if super::surface_state::SurfaceHistoryMut(&mut history).retry(generation.0, next, now) {
            target.try_insert(Deadline::<SurfaceSettleDeadline>::after(
                &clock,
                SURFACE_SETTLE_RETRY_INTERVAL,
            ));
            continue;
        }
        SurfacePresentation::Hidden.settle(surface, false, false);
        target
            .try_remove::<Deadline<SurfaceSettleDeadline>>()
            .try_insert(vmux_layout::hosted_page::SurfaceHandoffFailed);
        super::surface_state::SurfaceHistoryMut(&mut history).record(
            generation.0,
            SurfacePresentation::Hidden,
            true,
        );
        history.attempt = None;
    }
}

#[derive(SystemParam)]
struct ReadinessSync<'w, 's> {
    commands: Commands<'w, 's>,
}

impl ReadinessSync<'_, '_> {
    fn sync(
        &mut self,
        presentation: SurfacePresentation,
        entity: Entity,
        pending: bool,
        presentation_ready: bool,
        transition_ready: bool,
    ) {
        let presented = matches!(
            presentation,
            SurfacePresentation::Visible { opacity, .. } if opacity >= 1.0
        );
        if presented && !presentation_ready {
            self.commands
                .entity(entity)
                .try_insert(vmux_layout::hosted_page::SurfacePresentationReady);
        } else if !presented && presentation_ready {
            self.commands
                .entity(entity)
                .try_remove::<vmux_layout::hosted_page::SurfacePresentationReady>();
        }
        let transitioned = pending
            && matches!(
                presentation,
                SurfacePresentation::Visible { opacity, .. } if opacity >= 1.0
            );
        if transitioned && !transition_ready {
            self.commands
                .entity(entity)
                .try_insert(vmux_layout::hosted_page::SurfaceTransitionReady);
        } else if !transitioned && transition_ready {
            self.commands
                .entity(entity)
                .try_remove::<vmux_layout::hosted_page::SurfaceTransitionReady>();
        }
    }
}

fn confirm(
    completed: On<PresentationCompleted>,
    mut surfaces: Query<
        (
            &HostedSurfaceGeneration,
            &mut SurfaceHistory,
            Option<&vmux_layout::hosted_page::SurfaceHandoff>,
            Has<vmux_layout::hosted_page::SurfacePaintReady>,
            Has<vmux_layout::hosted_page::SurfacePresentationReady>,
            Has<vmux_layout::hosted_page::SurfaceTransitionReady>,
        ),
        With<HostedSurface>,
    >,
    views: Option<NonSendMut<WryWebViews>>,
    renderer: Option<NonSendMut<PageRenderer>>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut readiness: ReadinessSync,
) {
    let entity = completed.surface;
    let Ok((generation, mut history, handoff, paint_ready, presentation_ready, transition_ready)) =
        surfaces.get_mut(entity)
    else {
        return;
    };
    let Some(applied) = history.applied else {
        return;
    };
    if generation.0 != completed.generation
        || applied.generation != generation.0
        || applied.presentation != completed.presentation
        || !applied.settled
    {
        return;
    }
    readiness.sync(
        applied.presentation,
        entity,
        completed.pending,
        presentation_ready,
        transition_ready,
    );
    let (Some(mut views), Some(mut renderer)) = (views, renderer) else {
        return;
    };
    let Some(surface) = views.active.get(&entity) else {
        return;
    };
    let native = PlatformWebView(&surface.raw);
    if completed.cached && native.presentation_settled(1.0) {
        readiness
            .commands
            .write_message(vmux_layout::presentation::NativeSurfaceReused { surface: entity });
    }
    if completed.reusable
        && !super::surface_state::SurfaceHistoryOps(&history).remembered(
            generation.0,
            surface.navigation_revision(),
            applied.presentation,
        )
    {
        super::surface_state::SurfaceHistoryMut(&mut history).remember(
            generation.0,
            surface.navigation_revision(),
            applied.presentation,
            native.bounds(),
            native.presentation_settled(1.0),
        );
    }
    if views.replacements.contains_key(&entity)
        && (handoff.is_none() || paint_ready)
        && matches!(
            applied.presentation,
            SurfacePresentation::Visible { opacity, .. } if opacity >= 1.0
        )
    {
        let now = std::time::Instant::now();
        super::renderer::PageRendererDriver::commit_replacement(
            &mut views,
            &mut renderer,
            entity,
            now,
            proxy.as_deref(),
        );
    }
}
