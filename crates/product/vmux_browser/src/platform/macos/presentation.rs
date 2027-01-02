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
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, Instant};
use vmux_ecs::{CascadeRemovePlugin, PagePresented, PageTransition, UiStateFlushSet};
use vmux_page::{
    PagePlacement, PlatformWebView, SiblingOrder, WebViewPresentationSettled, WryWebViews,
};

use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::renderer::{PageRenderer, RetiredPage};
use super::surface_state::{
    AppliedSurfacePresentation, CachedNativeFrame, SURFACE_SETTLE_RETRY_INTERVAL,
    SURFACE_SETTLE_TIMEOUT, SurfaceHistory, SurfacePresentation, SurfaceSettleAttempt,
    SurfaceSettleDeadline,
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
    let now = Instant::from(&*clock);
    let stale = views
        .active
        .keys()
        .filter(|entity| !all_hosted.contains(**entity))
        .copied()
        .collect::<Vec<_>>();
    let held = views.active.len();
    for entity in stale {
        if let Some(surface) = views.replacements.remove(&entity) {
            renderer.retired.push(RetiredPage::from((surface, now)));
        }
        if let Some(surface) = views.active.remove(&entity) {
            renderer.retired.push(RetiredPage::from((surface, now)));
        }
    }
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
    let now = Instant::from(&*clock);
    let radius = settings
        .iter()
        .next()
        .map_or(LayoutSettings::default().radius, |s| s.radius) as f64;
    for mut item in &mut hosted {
        let (entity, generation) = (item.entity, item.generation.0);
        let Some(surface) = views.active.get(&entity) else {
            continue;
        };
        let (native, pending, layer) = (
            PlatformWebView(&surface.raw),
            item.handoff.is_some_and(|h| !h.retain_visible),
            frame_queries.presentation(entity),
        );
        let capturing_win = capturing.iter().any(|host| host.0 == item.page.window);
        let next = NextSurfacePresentation::from((
            &item,
            windows.get(item.page.window).ok(),
            capturing_win,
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
        let rect = Option::<wry::Rect>::from(native);
        let rev = u64::from(surface);
        let cached = reusable
            && layer == PresentationLayer::Incoming
            && item
                .history
                .cached
                .is_some_and(|c| c == (generation, rev, next, rect));
        let previous = item.history.applied;
        let same = !item.page.is_changed()
            && previous.is_some_and(|c| c.generation == generation && c.presentation == next);
        let applied =
            AppliedSurfacePresentation::from((previous, surface, generation, next, same, pending));
        item.history.applied = Some(applied);
        if applied.settled {
            item.history.attempt = None;
            commands
                .entity(entity)
                .try_remove::<Deadline<SurfaceSettleDeadline>>();
            commands.trigger(PresentationCompleted {
                surface: entity,
                generation,
                presentation: next,
                pending,
                reusable,
                cached,
            });
            continue;
        }
        let mut target = commands.entity(entity);
        target.try_remove::<(SurfacePresentationReady, SurfaceTransitionReady)>();
        let retry = match item.history.attempt.as_mut() {
            Some(c) if c.generation == generation && c.presentation == next => {
                now.saturating_duration_since(c.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                item.history.attempt = Some(SurfaceSettleAttempt {
                    generation,
                    presentation: next,
                    started: now,
                });
                true
            }
        };
        if retry {
            target.try_insert(Deadline::<SurfaceSettleDeadline>::from((
                &*clock,
                SURFACE_SETTLE_RETRY_INTERVAL,
            )));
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
            generation,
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
    if completed.cached && WebViewPresentationSettled::from((native, 1.0)).0 {
        commands.write_message(NativeSurfaceReused { surface: entity });
    }
    if completed.reusable
        && let SurfacePresentation::Visible {
            frame,
            opacity: 1.0,
            ..
        } = applied.presentation
    {
        let navigation_revision = u64::from(surface);
        let remembered = history.cached.is_some_and(|entry| {
            entry.generation == generation.0
                && entry.navigation_revision == navigation_revision
                && entry.frame == frame
        });
        if !remembered
            && Option::<wry::Rect>::from(native).is_some_and(|rect| frame == rect)
            && WebViewPresentationSettled::from((native, 1.0)).0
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
        && let Some(surface) = views.replacements.remove(&entity)
    {
        renderer
            .retired
            .push(RetiredPage::from((surface, Instant::from(&*clock))));
    }
}
