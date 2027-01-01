use std::time::Duration;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::Reflect;
use vmux_api::PageIcon;
pub use vmux_ecs::Loading;
use vmux_ecs::page::{HostsPage, PageReady, PrewarmedPage};
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::{PageIdentity, PageMetadata, PageOpenId, PageTransition};
use vmux_flex::prelude::*;

use crate::page_open::{PageNavigation, PageOpenTask};

use super::window::WindowHierarchy;

#[derive(Component)]
pub struct Browser;

#[derive(Component)]
pub struct LayoutCef;

#[derive(Component, Default)]
pub struct ReloadRevision(pub u64);

#[derive(Component, Clone, Debug, Reflect, Default)]
#[reflect(Component)]
pub struct NavigationState {
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(Component)]
pub struct HostedSurface(pub String);

impl From<&str> for HostedSurface {
    fn from(url: &str) -> Self {
        Self(url.to_string())
    }
}

#[derive(Bundle)]
pub struct HostedPageBundle {
    pub browser: Browser,
    pub surface: HostedSurface,
    pub hosts_page: HostsPage,
    pub metadata: PageMetadata,
    pub node: Node,
    pub visibility: Visibility,
}

impl<U: AsRef<str>, T: AsRef<str>> From<(U, T)> for HostedPageBundle {
    fn from((url, title): (U, T)) -> Self {
        Self::from((url, title, PageIcon::None))
    }
}

impl<U: AsRef<str>, T: AsRef<str>> From<(U, T, PageIcon)> for HostedPageBundle {
    fn from((url, title, icon): (U, T, PageIcon)) -> Self {
        let url = url.as_ref();
        let title = title.as_ref();
        Self {
            browser: Browser,
            surface: HostedSurface::from(url),
            hosts_page: HostsPage,
            metadata: PageMetadata {
                title: title.to_string(),
                url: url.to_string(),
                icon,
                bg_color: None,
            },
            node: Node {
                position_type: PositionType::Absolute,
                left: Val::Px(0.0),
                right: Val::Px(0.0),
                top: Val::Px(0.0),
                bottom: Val::Px(0.0),
                ..Default::default()
            },
            visibility: Visibility::Visible,
        }
    }
}

#[derive(Component, Clone, Debug, Default)]
pub struct Current {
    pub surface: Option<Entity>,
    pub metadata: PageMetadata,
}

#[derive(Component, Clone, Debug)]
pub struct Transition {
    pub request: PageOpenId,
    pub incoming: Entity,
    pub deadline: Option<Instant>,
    pub phase: Phase,
    pub readiness: Readiness,
    pub previous: Vec<Entity>,
}

impl From<(PageOpenId, Entity, Duration)> for Transition {
    fn from((request, incoming, timeout): (PageOpenId, Entity, Duration)) -> Self {
        let now = Instant::from(&Clock::default());
        Self {
            request,
            incoming,
            deadline: now.checked_add(timeout),
            phase: Phase::Loading,
            readiness: Readiness::default(),
            previous: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Readiness {
    loaded: bool,
    painted: bool,
    presented: bool,
}

pub struct ReadinessAdvance;

impl From<(&mut Readiness, &mut Phase, &mut Option<Instant>, AckKind)> for ReadinessAdvance {
    fn from(
        (readiness, phase, deadline, kind): (
            &mut Readiness,
            &mut Phase,
            &mut Option<Instant>,
            AckKind,
        ),
    ) -> Self {
        if matches!(*phase, Phase::Committed | Phase::Failed) {
            return Self;
        }
        match kind {
            AckKind::Loaded => readiness.loaded = true,
            AckKind::Painted => readiness.painted = true,
            AckKind::Presented => readiness.presented = true,
            AckKind::Failed => {
                *phase = Phase::Failed;
                *deadline = None;
                return Self;
            }
        }
        if readiness.loaded && *phase < Phase::Loaded {
            *phase = Phase::Loaded;
        }
        if readiness.loaded && readiness.painted && *phase < Phase::Painted {
            *phase = Phase::Painted;
        }
        if readiness.loaded && readiness.painted && readiness.presented && *phase < Phase::Presented
        {
            *phase = Phase::Presented;
        }
        if *phase != Phase::Presented {
            return Self;
        }
        *phase = Phase::Committed;
        *deadline = None;
        Self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Phase {
    Loading,
    Loaded,
    Painted,
    Presented,
    Committed,
    Failed,
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct SurfaceOpacity(pub f32);

#[derive(Message, Clone, Copy, Debug)]
pub struct Ack {
    pub surface: Entity,
    pub request: PageOpenId,
    pub kind: AckKind,
}

#[derive(Clone, Copy, Debug)]
pub enum AckKind {
    Loaded,
    Painted,
    Presented,
    Failed,
}

#[derive(EntityEvent)]
pub struct SurfaceCancelRequest {
    #[event_target]
    pub webview: Entity,
}

#[vmux_ecs::system_set]
pub struct HandoffCommitSet;

#[derive(Component)]
#[require(PageTransition)]
pub struct SurfaceHandoff {
    pub previous: Vec<Entity>,
    pub navigation: PageOpenId,
    pub baseline_navigation_revision: u64,
    pub navigation_started: bool,
    pub retain_visible: bool,
    pub fallback: Option<PageMetadata>,
    pub started_at: Duration,
    pub rollback: bool,
    pub error_fallback: bool,
}

impl SurfaceHandoff {
    pub const TIMEOUT: Duration = Duration::from_secs(10);
}

impl From<(Vec<Entity>, PageOpenId, u64, Duration)> for SurfaceHandoff {
    fn from(
        (previous, navigation, baseline_navigation_revision, started_at): (
            Vec<Entity>,
            PageOpenId,
            u64,
            Duration,
        ),
    ) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision,
            navigation_started: false,
            retain_visible: false,
            fallback: None,
            started_at,
            rollback: false,
            error_fallback: false,
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfacePaintReady;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfacePresentationReady;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfaceTransitionReady;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfaceHandoffFailed;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfaceBlocked;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfaceInteractionRestore;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct RetiredSurface;

#[derive(SystemParam)]
pub struct StackSurface<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    surfaces: Query<'w, 's, (), With<Browser>>,
    handoffs: Query<'w, 's, &'static SurfaceHandoff>,
    navigations: Query<'w, 's, &'static PageNavigation>,
    currents: Query<'w, 's, &'static Current>,
    transitions: Query<'w, 's, &'static Transition>,
}

impl StackSurface<'_, '_> {
    pub fn current(&self, stack: Entity) -> Option<Entity> {
        let current = self.currents.get(stack).ok()?.surface?;
        self.surfaces.contains(current).then_some(current)
    }

    pub fn incoming(&self, stack: Entity) -> Option<Entity> {
        let request = self.navigations.get(stack).ok()?.0;
        self.incoming_for(stack, request)
    }

    pub fn incoming_for(&self, stack: Entity, request: PageOpenId) -> Option<Entity> {
        if let Ok(transition) = self.transitions.get(stack) {
            let incoming = transition.incoming;
            if transition.request == request && self.surfaces.contains(incoming) {
                return Some(incoming);
            }
        }
        let children = self.children.get(stack).ok()?;
        children.iter().find(|child| {
            self.surfaces.contains(*child)
                && self
                    .handoffs
                    .get(*child)
                    .is_ok_and(|handoff| handoff.navigation == request)
        })
    }

    pub fn is_current(&self, stack: Entity, surface: Entity) -> bool {
        self.current(stack) == Some(surface)
    }

    pub fn is_settled(&self, stack: Entity, surface: Entity) -> bool {
        self.currents.get(stack).is_ok_and(|current| {
            !self.transitions.contains(stack) && current.surface == Some(surface)
        }) || !self.handoffs.contains(surface) && self.is_current(stack, surface)
    }
}

#[derive(Component, Default)]
pub struct WarmPageReservation(pub Option<Entity>);

#[derive(Component)]
#[require(PrewarmedPage, WarmPageReservation)]
pub struct WarmPageSpare {
    pub url: &'static str,
}

#[derive(SystemParam)]
pub struct RendererPool<'w, 's> {
    spares: Query<
        'w,
        's,
        (
            Entity,
            &'static WarmPageSpare,
            &'static mut WarmPageReservation,
        ),
        (With<PageReady>, Without<SurfaceHandoffFailed>),
    >,
    windows: WindowHierarchy<'w, 's>,
    requests: Query<'w, 's, &'static PageOpenTask>,
    navigations: Query<'w, 's, &'static PageNavigation>,
    commands: Commands<'w, 's>,
}

impl RendererPool<'_, '_> {
    pub fn take(&mut self, url: &str, request: Entity) -> Option<Entity> {
        let task = self.requests.get(request).ok()?;
        if !self
            .navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.0 == task.id)
        {
            return None;
        }
        let window = self.windows.get(task.stack);
        for (entity, spare, mut reservation) in &mut self.spares {
            if spare.url != url || reservation.0.is_some() || self.windows.get(entity) != window {
                continue;
            }
            reservation.0 = Some(request);
            self.commands.entity(entity).remove::<(
                WarmPageSpare,
                WarmPageReservation,
                PrewarmedPage,
                SurfacePaintReady,
                SurfacePresentationReady,
                SurfaceTransitionReady,
                PageIdentity,
            )>();
            return Some(entity);
        }
        None
    }
}
