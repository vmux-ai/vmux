use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::BinIpcBlocked;
use vmux_ecs::{PageMetadata, PageNavigation, PageOpenId, PageTransition};

use crate::cef::Browser;
use crate::page_slot::{Current, Transition};

pub use routing::HostedPagePlugin;

mod handoff;
mod routing;
#[cfg(test)]
mod tests;

#[derive(EntityEvent)]
pub struct SurfaceCancelRequest {
    #[event_target]
    pub webview: Entity,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HandoffCommitSet;

#[derive(Component)]
pub(crate) struct Surface(String);

impl Surface {
    pub(crate) fn new(url: &str) -> Self {
        Self(url.to_string())
    }
}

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
    pub(crate) rollback: bool,
    pub(crate) error_fallback: bool,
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

    pub(crate) fn retaining(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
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

    fn rollback(previous: Vec<Entity>, navigation: PageOpenId, now: Duration) -> Self {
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

    fn with_error_fallback(mut self) -> Self {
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
#[require(BinIpcBlocked)]
pub struct SurfaceBlocked;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub struct SurfaceInteractionRestore;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct RetiredSurface;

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
        let request = vmux_ecs::PageNavigationOps(*self.navigations.get(stack).ok()?).id();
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
