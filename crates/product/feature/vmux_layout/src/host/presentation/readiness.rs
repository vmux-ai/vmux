use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_contract::layout::NativeSurfaceReused;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{Active, PagePresented, PageTransition};

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::hosted_page::{SurfaceBlocked, SurfaceHandoff, SurfacePresentationReady};
use crate::page_slot::{Current as SlotCurrent, Transition as SlotTransition};
use crate::stack::Stack;

use super::commit::{NativeSettlePhase, PresentationDirty, PresentationSettlePhase};
use super::transition::Transition;

pub(super) struct ReadinessPlugin;

impl Plugin for ReadinessPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<DescendantReadiness>()
            .add_message::<NativeReuseReadiness>()
            .add_systems(
                PostUpdate,
                check_transitions
                    .in_set(PresentationSettlePhase::Readiness)
                    .run_if(on_message::<PresentationDirty>),
            )
            .add_systems(
                PostUpdate,
                (check_transitions, check_native_reuse)
                    .chain()
                    .in_set(NativeSettlePhase::Check),
            );
    }
}

#[derive(Message, Default)]
pub(super) struct DescendantReadiness(pub(super) HashSet<Entity>);

#[derive(Message, Default)]
pub(super) struct NativeReuseReadiness(pub(super) HashSet<Entity>);

#[derive(QueryData)]
struct ReadinessNode {
    children: Option<&'static Children>,
    parent: Option<&'static ChildOf>,
    is_stack: Has<Stack>,
    is_active: Has<Active>,
    is_browser: Has<Browser>,
    hosts_page: Has<HostsPage>,
    slot_current: Option<&'static SlotCurrent>,
    slot_transition: Option<&'static SlotTransition>,
    page_ready: Has<PageReady>,
    page_presented: Has<PagePresented>,
    surface_presentation_ready: Has<SurfacePresentationReady>,
    pending_reveal: Has<PendingWebviewReveal>,
    handoff: Has<SurfaceHandoff>,
    blocked: Has<SurfaceBlocked>,
    page_transition: Has<PageTransition>,
}

fn check_transitions(
    pending: Populated<Entity, With<Transition>>,
    nodes: Query<ReadinessNode>,
    mut out: MessageWriter<DescendantReadiness>,
) {
    let is_ready = |node: &ReadinessNodeItem<'_, '_>| {
        node.is_browser
            && node.page_ready
            && node.page_presented
            && node.surface_presentation_ready
            && !node.pending_reveal
            && !node.handoff
            && !node.blocked
            && !node.page_transition
    };
    let stack_ready = |stack: Entity| {
        let Ok(node) = nodes.get(stack) else {
            return false;
        };
        let hosted_fallback = match node.slot_current {
            Some(current) => {
                if node.slot_transition.is_some() {
                    return false;
                }
                if let Some(surface) = current.surface {
                    let Ok(sn) = nodes.get(surface) else {
                        return false;
                    };
                    if !sn.parent.is_some_and(|p| p.parent() == stack) {
                        return false;
                    }
                    return is_ready(&sn);
                }
                false
            }
            None => true,
        };
        let Some(descendants) = node.children else {
            return false;
        };
        let mut found = false;
        for surface in descendants.iter() {
            let Ok(sn) = nodes.get(surface) else {
                continue;
            };
            if !sn.is_browser {
                continue;
            }
            found = true;
            if !is_ready(&sn) || (sn.hosts_page && !hosted_fallback) {
                return false;
            }
        }
        found
    };
    let mut ready = HashSet::new();
    for root in &pending {
        if nodes.get(root).is_ok_and(|node| node.is_stack) {
            if stack_ready(root) {
                ready.insert(root);
            }
            continue;
        }
        let mut walk = vec![root];
        let mut found = false;
        let mut ok = true;
        while let Some(entity) = walk.pop() {
            let Ok(node) = nodes.get(entity) else {
                continue;
            };
            if node.is_stack {
                if !node.is_active {
                    continue;
                }
                found = true;
                if !stack_ready(entity) {
                    ok = false;
                    break;
                }
            } else if node.is_browser {
                found = true;
                if !is_ready(&node) {
                    ok = false;
                    break;
                }
            } else if let Some(descendants) = node.children {
                walk.extend(descendants.iter());
            }
        }
        if found && ok {
            ready.insert(root);
        }
    }
    out.write(DescendantReadiness(ready));
}

fn check_native_reuse(
    mut reused: PopulatedMessageReader<NativeSurfaceReused>,
    pending: Query<Entity, With<Transition>>,
    nodes: Query<ReadinessNode>,
    mut out: MessageWriter<NativeReuseReadiness>,
) {
    let mut surfaces = HashSet::new();
    for event in reused.read() {
        surfaces.insert(event.surface);
    }
    let is_hosted_ready = |node: &ReadinessNodeItem<'_, '_>| {
        node.is_browser
            && node.hosts_page
            && node.page_ready
            && node.page_presented
            && node.surface_presentation_ready
            && !node.pending_reveal
            && !node.handoff
            && !node.blocked
            && !node.page_transition
    };
    let mut ready = HashSet::new();
    for root in &pending {
        let mut walk = vec![root];
        let mut found = false;
        let mut ok = true;
        while let Some(entity) = walk.pop() {
            let Ok(node) = nodes.get(entity) else {
                continue;
            };
            if node.is_stack {
                if !node.is_active {
                    continue;
                }
                found = true;
                let surface_ok = node
                    .slot_current
                    .and_then(|current| current.surface)
                    .is_some_and(|surface| {
                        surfaces.contains(&surface)
                            && nodes
                                .get(surface)
                                .is_ok_and(|surface_node| is_hosted_ready(&surface_node))
                    });
                if !surface_ok {
                    ok = false;
                    break;
                }
            } else if node.is_browser {
                found = true;
                if !(is_hosted_ready(&node) && surfaces.contains(&entity)) {
                    ok = false;
                    break;
                }
            } else if let Some(children) = node.children {
                walk.extend(children.iter());
            }
        }
        if found && ok {
            ready.insert(root);
        }
    }
    out.write(NativeReuseReadiness(ready));
}
