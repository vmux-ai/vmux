use std::collections::HashSet;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{Active, PagePresented, PageTransition};

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::hosted_page::{SurfaceBlocked, SurfaceHandoff, SurfacePresentationReady};
use crate::page_slot::{Current as SlotCurrent, CurrentOps, Transition as SlotTransition};
use crate::stack::Stack;

#[derive(SystemParam)]
pub(super) struct PresentationReadiness<'w, 's> {
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    stacks: Query<'w, 's, (), With<Stack>>,
    active_stacks: Query<'w, 's, (), (With<Stack>, With<Active>)>,
    surfaces: Query<'w, 's, (), With<Browser>>,
    slots: Query<'w, 's, (&'static SlotCurrent, Option<&'static SlotTransition>), With<Stack>>,
    hosted_ready: Query<
        'w,
        's,
        (),
        (
            With<Browser>,
            With<HostsPage>,
            With<PageReady>,
            With<PagePresented>,
            With<SurfacePresentationReady>,
            Without<PendingWebviewReveal>,
            Without<SurfaceHandoff>,
            Without<SurfaceBlocked>,
            Without<PageTransition>,
        ),
    >,
    direct_ready: Query<
        'w,
        's,
        (),
        (
            With<Browser>,
            Without<HostsPage>,
            With<PageReady>,
            With<PagePresented>,
            With<SurfacePresentationReady>,
            Without<PendingWebviewReveal>,
            Without<SurfaceHandoff>,
            Without<SurfaceBlocked>,
            Without<PageTransition>,
        ),
    >,
}

impl PresentationReadiness<'_, '_> {
    pub(super) fn reused_branch(&self, entity: Entity, reused: &HashSet<Entity>) -> Option<bool> {
        if self.stacks.contains(entity) {
            if !self.active_stacks.contains(entity) {
                return None;
            }
            let Ok((current, _)) = self.slots.get(entity) else {
                return Some(false);
            };
            let Some(surface) = CurrentOps(current).surface() else {
                return Some(false);
            };
            return Some(self.hosted_ready.contains(surface) && reused.contains(&surface));
        }
        if self.surfaces.contains(entity) {
            return Some(self.hosted_ready.contains(entity) && reused.contains(&entity));
        }
        let children = self.children.get(entity).ok()?;
        let mut found = false;
        for child in children.iter() {
            let Some(ready) = self.reused_branch(child, reused) else {
                continue;
            };
            found = true;
            if !ready {
                return Some(false);
            }
        }
        found.then_some(true)
    }

    pub(super) fn descendant(&self, entity: Entity) -> bool {
        if self.stacks.contains(entity) {
            return self.stack(entity);
        }
        self.branch(entity).unwrap_or(false)
    }

    fn branch(&self, entity: Entity) -> Option<bool> {
        if self.stacks.contains(entity) {
            if !self.active_stacks.contains(entity) {
                return None;
            }
            return Some(self.stack(entity));
        }
        if self.surfaces.contains(entity) {
            return Some(self.hosted_ready.contains(entity) || self.direct_ready.contains(entity));
        }
        let descendants = self.children.get(entity).ok()?;
        let mut found = false;
        for child in descendants.iter() {
            let Some(ready) = self.branch(child) else {
                continue;
            };
            found = true;
            if !ready {
                return Some(false);
            }
        }
        found.then_some(true)
    }

    fn stack(&self, stack: Entity) -> bool {
        let hosted_fallback = match self.slots.get(stack) {
            Ok((current, transition)) => {
                if transition.is_some() {
                    return false;
                }
                if let Some(surface) = CurrentOps(current).surface() {
                    if !self
                        .parents
                        .get(surface)
                        .is_ok_and(|parent| parent.parent() == stack)
                    {
                        return false;
                    }
                    return self.hosted_ready.contains(surface)
                        || self.direct_ready.contains(surface);
                }
                false
            }
            Err(_) => true,
        };
        let Ok(descendants) = self.children.get(stack) else {
            return false;
        };
        let mut found = false;
        for surface in descendants
            .iter()
            .filter(|surface| self.surfaces.contains(*surface))
        {
            found = true;
            let ready = self.direct_ready.contains(surface)
                || hosted_fallback && self.hosted_ready.contains(surface);
            if !ready {
                return false;
            }
        }
        found
    }
}
