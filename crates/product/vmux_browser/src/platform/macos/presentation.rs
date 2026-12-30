use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::ApplyDeferred;
use bevy_log::prelude::error;
use bevy_window::prelude::*;
use bevy_winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_cef::prelude::HostWindow;
use vmux_contract::layout::surface::{
    LayoutCef, SurfaceBlocked, SurfaceHandoff, SurfaceHandoffFailed, SurfaceOpacity,
    SurfacePaintReady, SurfacePresentationReady, SurfaceTransitionReady, WarmPageSpare,
};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_contract::layout::{
    LayoutSettings, NativeSelectionCommitted, NativeSurfaceReused, PendingWebviewReveal,
};
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{CascadeRemovePlugin, PagePresented, PageTransition, UiStateFlushSet};
use vmux_page::{PagePlacement, PlatformWebView, SiblingOrder, WryWebViews};

use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::renderer::PageRenderer;
use super::surface_state::{
    AppliedSurfacePresentation, CachedNativeFrame, SURFACE_SETTLE_RETRY_INTERVAL, SurfaceHistory,
    SurfacePresentation, SurfaceSettleAttempt, SurfaceSettleDeadline,
};
use crate::host::LayoutPointerCapture;
use crate::present::{AllCorners, FocusRing, NativeSurfaceSet, PaneFrame, WindowFrameQueries};

pub(super) struct SurfacePresentationPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct NativeFinalizeSet;

impl Plugin for SurfacePresentationPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(
            (
                DeadlinePlugin::<SurfaceSettleDeadline>::default(),
                CascadeRemovePlugin::<
                    HostedSurface,
                    (SurfaceHistory, Deadline<SurfaceSettleDeadline>),
                >::default(),
                CascadeRemovePlugin::<
                    HostedSurfaceGeneration,
                    (SurfaceHistory, Deadline<SurfaceSettleDeadline>),
                >::default(),
            ),
        )
        .add_message::<NativeSurfaceReused>()
        .add_message::<NativeSelectionCommitted>()
        .add_observer(confirm)
        .add_systems(
            PostUpdate,
            (initialize, collect, place, ApplyDeferred)
                .chain()
                .in_set(NativeSurfaceSet::Place)
                .after(UiStateFlushSet)
                .after(crate::BrowserSystemSet::SyncWindowedFrames),
        )
        .add_systems(
            PostUpdate,
            (initialize, place, ApplyDeferred)
                .chain()
                .in_set(NativeSurfaceSet::Finalize)
                .in_set(NativeFinalizeSet)
                .run_if(on_message::<NativeSelectionCommitted>),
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

#[derive(QueryData)]
#[query_data(mutable)]
struct HostedPresentation {
    entity: Entity,
    history: &'static mut SurfaceHistory,
    page: Ref<'static, HostedSurface>,
    generation: &'static HostedSurfaceGeneration,
    handoff: Option<&'static SurfaceHandoff>,
    opacity: Option<&'static SurfaceOpacity>,
    frame: Option<&'static PaneFrame>,
    ring: Option<&'static FocusRing>,
    all_corners: Option<&'static AllCorners>,
    warm_spare: Has<WarmPageSpare>,
    paint_ready: Has<SurfacePaintReady>,
    ready: Has<PageReady>,
    presented: Has<PagePresented>,
    blocked: Has<SurfaceBlocked>,
    transitioning: Has<PageTransition>,
    revealing: Has<PendingWebviewReveal>,
}

pub(super) struct PaintsInFront(pub(super) bool);

impl From<PagePlacement> for PaintsInFront {
    fn from(placement: PagePlacement) -> Self {
        Self(matches!(
            placement,
            PagePlacement::Layout | PagePlacement::Modal
        ))
    }
}

pub(super) struct PointerOrder(pub(super) Option<SiblingOrder>);

impl From<(PagePlacement, bool, bool, PresentationLayer)> for PointerOrder {
    fn from(
        (placement, capturing, pending, presentation): (
            PagePlacement,
            bool,
            bool,
            PresentationLayer,
        ),
    ) -> Self {
        if capturing && placement == PagePlacement::Pane {
            return Self(Some(SiblingOrder::Back));
        }
        match presentation {
            PresentationLayer::Retained => return Self(Some(SiblingOrder::Front)),
            PresentationLayer::Incoming => return Self(Some(SiblingOrder::Back)),
            PresentationLayer::Current | PresentationLayer::Hidden => {}
        }
        if pending {
            return Self(Some(SiblingOrder::Front));
        }
        Self(match placement {
            PagePlacement::Layout if !capturing => Some(SiblingOrder::Back),
            PagePlacement::Layout | PagePlacement::Modal => Some(SiblingOrder::Front),
            PagePlacement::Pane => Some(SiblingOrder::Front),
        })
    }
}

struct NextSurfacePresentation(SurfacePresentation);

impl<'a>
    From<(
        &'a HostedPresentationItem<'_, '_>,
        Option<&'a Window>,
        bool,
        f64,
        PresentationLayer,
    )> for NextSurfacePresentation
{
    fn from(
        (item, window, capturing, radius, layer): (
            &'a HostedPresentationItem<'_, '_>,
            Option<&'a Window>,
            bool,
            f64,
            PresentationLayer,
        ),
    ) -> Self {
        if item.warm_spare && item.ready {
            return Self(SurfacePresentation::Hidden);
        }
        let placement = item.page.placement;
        let frame = match placement {
            PagePlacement::Layout => window.map(|window| PaneFrame {
                left: 0.0,
                top: 0.0,
                width: window.width(),
                height: window.height(),
            }),
            PagePlacement::Pane | PagePlacement::Modal => item.frame.copied(),
        };
        let Some(frame) = frame else {
            return Self(SurfacePresentation::Hidden);
        };
        let pending = item.handoff.is_some_and(|h| !h.retain_visible);
        let opacity = if item
            .handoff
            .is_some_and(|h| !item.paint_ready && !h.retain_visible)
        {
            0.0
        } else {
            match item.opacity {
                Some(opacity) => opacity.0,
                None if pending => 0.0,
                None => 1.0,
            }
        };
        Self(SurfacePresentation::Visible {
            frame,
            radius,
            opacity,
            all_corners: item.all_corners.is_some_and(|corners| corners.0),
            ring: item.ring.copied().unwrap_or_default(),
            order: PointerOrder::from((placement, capturing, pending, layer)).0,
        })
    }
}

fn initialize(
    surfaces: Populated<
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

fn collect(
    If(mut views): If<NonSendMut<WryWebViews>>,
    If(mut renderer): If<NonSendMut<PageRenderer>>,
    all_hosted: Query<(), With<HostsPage>>,
    histories: Query<Entity, With<SurfaceHistory>>,
    clock: Res<Clock>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let now = clock.now();
    let stale = views
        .active
        .keys()
        .filter(|entity| !all_hosted.contains(**entity))
        .copied()
        .collect::<Vec<_>>();
    let held = views.active.len();
    for entity in stale {
        renderer.retire_page(&mut views, entity, now, proxy.as_deref());
    }
    renderer.collect_retired(now, proxy.as_deref());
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
    If(views): If<NonSend<WryWebViews>>,
    mut hosted: Populated<HostedPresentation, With<HostsPage>>,
    windows: Query<&Window>,
    capturing: Query<&HostWindow, (With<LayoutCef>, LayoutPointerCapture)>,
    settings: Query<&LayoutSettings>,
    frame_queries: WindowFrameQueries,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    let now = clock.now();
    let radius = settings
        .iter()
        .next()
        .map_or(LayoutSettings::default().radius, |settings| settings.radius)
        as f64;
    for mut item in &mut hosted {
        let entity = item.entity;
        let Some(surface) = views.active.get(&entity) else {
            continue;
        };
        let native = PlatformWebView(&surface.raw);
        let pending = item.handoff.is_some_and(|h| !h.retain_visible);
        let layer = frame_queries.presentation(entity);
        let next = NextSurfacePresentation::from((
            &item,
            windows.get(item.page.window).ok(),
            capturing.iter().any(|host| host.0 == item.page.window),
            radius,
            layer,
        ))
        .0;
        let reusable = item.ready
            && item.presented
            && item.handoff.is_none()
            && !item.blocked
            && !item.transitioning
            && !item.revealing
            && !views.replacements.contains_key(&entity);
        let cached = reusable
            && layer == PresentationLayer::Incoming
            && item.history.cached.is_some_and(|cached| {
                cached.matches(
                    item.generation.0,
                    surface.navigation_revision(),
                    next,
                    Option::<wry::Rect>::from(native),
                )
            });
        let previous = item.history.applied;
        let same = !item.page.is_changed()
            && previous.is_some_and(|current| {
                current.generation == item.generation.0 && current.presentation == next
            });
        let applied = AppliedSurfacePresentation::from((
            previous,
            surface,
            item.generation.0,
            next,
            same,
            pending,
        ));
        item.history.applied = Some(applied);
        if applied.settled {
            item.history.attempt = None;
            commands
                .entity(entity)
                .try_remove::<Deadline<SurfaceSettleDeadline>>();
            commands.trigger(PresentationCompleted {
                surface: entity,
                generation: item.generation.0,
                presentation: next,
                pending,
                reusable,
                cached,
            });
            continue;
        }
        let mut target = commands.entity(entity);
        target.try_remove::<(SurfacePresentationReady, SurfaceTransitionReady)>();
        if SurfaceSettleAttempt::should_retry(
            &mut item.history.attempt,
            item.generation.0,
            next,
            now,
        ) {
            target.try_insert(Deadline::<SurfaceSettleDeadline>::after(
                &clock,
                SURFACE_SETTLE_RETRY_INTERVAL,
            ));
            continue;
        }
        let _ = surface
            .raw
            .set_visible(false)
            .inspect_err(|e| error!("vmux_page: set_visible failed: {e}"));
        target
            .try_remove::<Deadline<SurfaceSettleDeadline>>()
            .try_insert(SurfaceHandoffFailed);
        item.history.applied = Some(AppliedSurfacePresentation {
            generation: item.generation.0,
            presentation: SurfacePresentation::Hidden,
            settled: true,
        });
        item.history.attempt = None;
    }
}

fn confirm(
    completed: On<PresentationCompleted>,
    mut surfaces: Query<
        (
            &HostedSurfaceGeneration,
            &mut SurfaceHistory,
            Option<&SurfaceHandoff>,
            Has<SurfacePaintReady>,
            Has<SurfacePresentationReady>,
            Has<SurfaceTransitionReady>,
        ),
        With<HostedSurface>,
    >,
    views: Option<NonSendMut<WryWebViews>>,
    renderer: Option<NonSendMut<PageRenderer>>,
    clock: Res<Clock>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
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
    let presented = matches!(
        applied.presentation,
        SurfacePresentation::Visible { opacity, .. } if opacity >= 1.0
    );
    if presented && !presentation_ready {
        commands.entity(entity).try_insert(SurfacePresentationReady);
    } else if !presented && presentation_ready {
        commands
            .entity(entity)
            .try_remove::<SurfacePresentationReady>();
    }
    let transitioned = completed.pending && presented;
    if transitioned && !transition_ready {
        commands.entity(entity).try_insert(SurfaceTransitionReady);
    } else if !transitioned && transition_ready {
        commands
            .entity(entity)
            .try_remove::<SurfaceTransitionReady>();
    }
    let (Some(mut views), Some(mut renderer)) = (views, renderer) else {
        return;
    };
    let Some(surface) = views.active.get(&entity) else {
        return;
    };
    let native = PlatformWebView(&surface.raw);
    if completed.cached && native.presentation_settled(1.0) {
        commands.write_message(NativeSurfaceReused { surface: entity });
    }
    if completed.reusable
        && let SurfacePresentation::Visible {
            frame,
            opacity: 1.0,
            ..
        } = applied.presentation
    {
        let navigation_revision = surface.navigation_revision();
        let remembered = history.cached.is_some_and(|entry| {
            entry.generation == generation.0
                && entry.navigation_revision == navigation_revision
                && entry.frame == frame
        });
        if !remembered
            && SurfacePresentation::frame_matches(frame, Option::<wry::Rect>::from(native))
            && native.presentation_settled(1.0)
        {
            history.cached = Some(CachedNativeFrame {
                generation: generation.0,
                navigation_revision,
                frame,
            });
        }
    }
    if views.replacements.contains_key(&entity)
        && (handoff.is_none() || paint_ready)
        && matches!(
            applied.presentation,
            SurfacePresentation::Visible { opacity, .. } if opacity >= 1.0
        )
    {
        let now = clock.now();
        renderer.commit_replacement(&mut views, entity, now, proxy.as_deref());
    }
}
