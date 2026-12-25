use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_reflect::Reflect;
use vmux_api::PageIcon;
use vmux_flex::prelude::*;

use crate::page::{HostsPage, PageReady, PrewarmedPage};
use crate::{
    PageIdentity, PageMetadata, PageNavigation, PageNavigationOps, PageOpenId, PageOpenTask,
    PageTransition,
};

use super::window::WindowHierarchy;

#[derive(Component)]
pub struct Browser;

#[derive(Component)]
pub struct LayoutCef;

#[derive(Component, Default)]
pub struct ReloadRevision(pub u64);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct Loading;

#[derive(Component, Clone, Debug, Reflect, Default)]
#[reflect(Component)]
pub struct NavigationState {
    pub can_go_back: bool,
    pub can_go_forward: bool,
}

#[derive(Component)]
pub struct HostedSurface(pub String);

impl HostedSurface {
    pub fn new(url: &str) -> Self {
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

impl HostedPageBundle {
    pub fn new(url: &str, title: &str) -> Self {
        Self::with_icon(url, title, PageIcon::None)
    }

    pub fn with_icon(url: &str, title: &str, icon: PageIcon) -> Self {
        Self {
            browser: Browser,
            surface: HostedSurface::new(url),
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

impl Current {
    pub fn new(surface: Option<Entity>, metadata: PageMetadata) -> Self {
        Self { surface, metadata }
    }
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

impl Transition {
    pub fn new(request: PageOpenId, incoming: Entity, timeout: Duration) -> Self {
        let now = Instant::now();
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

impl Readiness {
    pub fn advance(&mut self, phase: &mut Phase, deadline: &mut Option<Instant>, kind: AckKind) {
        if phase.is_terminal() {
            return;
        }
        match kind {
            AckKind::Loaded => self.loaded = true,
            AckKind::Painted => self.painted = true,
            AckKind::Presented => self.presented = true,
            AckKind::Failed => {
                *phase = Phase::Failed;
                *deadline = None;
                return;
            }
        }
        if self.loaded {
            phase.advance_to(Phase::Loaded);
        }
        if self.loaded && self.painted {
            phase.advance_to(Phase::Painted);
        }
        if self.loaded && self.painted && self.presented {
            phase.advance_to(Phase::Presented);
        }
        if *phase != Phase::Presented {
            return;
        }
        *phase = Phase::Committed;
        *deadline = None;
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

impl Phase {
    fn advance_to(&mut self, next: Self) {
        if *self < next && *self != Self::Failed {
            *self = next;
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Committed | Self::Failed)
    }
}

#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct SurfaceOpacity(pub f32);

#[derive(Message, Clone, Copy, Debug)]
pub struct Ack {
    pub surface: Entity,
    pub request: PageOpenId,
    pub kind: AckKind,
}

impl Ack {
    pub fn new(surface: Entity, request: PageOpenId, kind: AckKind) -> Self {
        Self {
            surface,
            request,
            kind,
        }
    }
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

#[crate::system_set]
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

    pub fn new(
        previous: Vec<Entity>,
        navigation: PageOpenId,
        baseline_navigation_revision: u64,
        now: Duration,
    ) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision,
            navigation_started: false,
            retain_visible: false,
            fallback: None,
            started_at: now,
            rollback: false,
            error_fallback: false,
        }
    }

    pub fn retaining(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision: 0,
            navigation_started: false,
            retain_visible: true,
            fallback: None,
            started_at: now,
            rollback: false,
            error_fallback: false,
        }
    }

    pub fn rollback(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
        Self {
            previous,
            navigation,
            baseline_navigation_revision: 0,
            navigation_started: false,
            retain_visible: true,
            fallback: None,
            started_at: now,
            rollback: true,
            error_fallback: false,
        }
    }

    pub fn with_fallback(mut self, fallback: Option<PageMetadata>) -> Self {
        self.fallback = fallback;
        self
    }

    pub fn with_error_fallback(mut self) -> Self {
        self.error_fallback = true;
        self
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
        let request = PageNavigationOps(*self.navigations.get(stack).ok()?).id();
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
            .is_ok_and(|navigation| PageNavigationOps(*navigation).matches(task.id))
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
