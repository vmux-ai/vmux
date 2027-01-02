use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_contract::PageNavigation;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::time::Clock;
use vmux_ecs::{PageMetadata, PagePresented};

use crate::cef::Browser;
use crate::hosted_page::{
    SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady,
};
use crate::presentation::Transition as PresentationTransition;

use super::SlotStep;
use super::state::{AckKind, Current, SurfaceOpacity, Transition};

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                prepare,
                ApplyDeferred,
                advance_initial_readiness,
                ApplyDeferred,
            )
                .chain()
                .in_set(SlotStep::Prepare),
        );
    }
}

#[derive(QueryData)]
struct SlotNode {
    current: Option<&'static Current>,
    parent: Option<&'static ChildOf>,
    metadata: Option<&'static PageMetadata>,
    browser: Has<Browser>,
    transition: Option<&'static PresentationTransition>,
    navigation: Option<&'static PageNavigation>,
}

fn prepare(
    handoffs: Populated<(Entity, &SurfaceHandoff, &ChildOf), Changed<SurfaceHandoff>>,
    nodes: Query<SlotNode>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock.as_deref().map_or_else(Instant::now, Instant::from);
    for (incoming, handoff, parent) in &handoffs {
        let stack = parent.parent();
        let Ok(stack_node) = nodes.get(stack) else {
            continue;
        };
        if !stack_node
            .navigation
            .is_some_and(|n| n.0 == handoff.navigation)
        {
            continue;
        }
        let mut cursor = stack;
        let mut previous_stack = None;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&cursor) {
                break;
            }
            visited.push(cursor);
            let Some(step) = nodes.get(cursor).ok().and_then(|n| n.transition) else {
                break;
            };
            previous_stack = Some(step.outgoing);
            cursor = step.outgoing;
        }
        let current = stack_node
            .current
            .and_then(|c| c.surface)
            .filter(|s| {
                nodes
                    .get(*s)
                    .ok()
                    .and_then(|n| n.parent)
                    .is_some_and(|p| p.parent() == stack)
            })
            .or_else(|| handoff.retain_visible.then_some(incoming))
            .or_else(|| {
                handoff
                    .previous
                    .iter()
                    .copied()
                    .find(|s| nodes.get(*s).is_ok_and(|n| n.browser))
            });
        let pending = nodes
            .get(incoming)
            .ok()
            .and_then(|n| n.metadata)
            .or(stack_node.metadata)
            .cloned()
            .unwrap_or_default();
        let prev_node = previous_stack.and_then(|p| nodes.get(p).ok());
        let current_meta = current.and_then(|s| nodes.get(s).ok().and_then(|n| n.metadata));
        let mut committed = handoff.fallback.clone();
        if committed.is_none() && current.is_some_and(|s| s != incoming) {
            committed = current_meta.cloned();
        }
        if committed.is_none() {
            committed = [
                stack_node.current,
                prev_node.as_ref().and_then(|n| n.current),
            ]
            .into_iter()
            .flatten()
            .find(|c| !c.metadata.url.is_empty())
            .map(|c| c.metadata.clone());
        }
        if committed.is_none() {
            committed = prev_node
                .and_then(|n| n.metadata)
                .or_else(|| {
                    stack_node
                        .metadata
                        .filter(|c| !c.url.is_empty() && c.url != pending.url)
                })
                .or(current_meta)
                .cloned();
        }
        let committed = committed.unwrap_or_default();
        let mut transition =
            Transition::from((handoff.navigation, incoming, Duration::from_secs(10)));
        transition.deadline = now.checked_add(Duration::from_secs(10));
        commands.entity(stack).insert((
            Current {
                surface: current,
                metadata: committed,
            },
            transition,
            pending,
        ));
    }
}

fn advance_initial_readiness(
    handoffs: Populated<
        (
            Entity,
            &SurfaceHandoff,
            &ChildOf,
            Has<PageReady>,
            Has<SurfacePaintReady>,
            Has<SurfacePresentationReady>,
            Has<PagePresented>,
            Has<SurfaceHandoffFailed>,
        ),
        Changed<SurfaceHandoff>,
    >,
    hosted: Query<(), With<HostsPage>>,
    mut stacks: Query<(&mut Transition, Option<&Current>)>,
    mut commands: Commands,
) {
    for (incoming, handoff, parent, ready, painted, native_presented, presented, failed) in
        &handoffs
    {
        let Ok((mut transition, current)) = stacks.get_mut(parent.parent()) else {
            continue;
        };
        if transition.incoming != incoming || transition.request != handoff.navigation {
            continue;
        }
        transition.previous = handoff.previous.clone();
        if let Some(surface) = current.and_then(|c| c.surface)
            && surface != incoming
            && !transition.previous.contains(&surface)
        {
            transition.previous.push(surface);
        }
        let acks = if failed {
            [
                (true, AckKind::Failed),
                (false, AckKind::Loaded),
                (false, AckKind::Painted),
            ]
        } else {
            [
                (ready, AckKind::Loaded),
                (painted, AckKind::Painted),
                (
                    native_presented || (!hosted.contains(incoming) && presented),
                    AckKind::Presented,
                ),
            ]
        };
        for (active, ack) in acks {
            if active {
                let transition = &mut *transition;
                let _ = super::ReadinessAdvance::from((
                    &mut transition.readiness,
                    &mut transition.phase,
                    &mut transition.deadline,
                    ack,
                ));
            }
        }
        commands
            .entity(incoming)
            .try_insert(SurfaceOpacity(1.0))
            .try_remove::<SurfaceTransitionReady>();
        if let Some(surface) = current.and_then(|c| c.surface)
            && surface != incoming
        {
            commands.entity(surface).try_insert(SurfaceOpacity(1.0));
        }
    }
}
