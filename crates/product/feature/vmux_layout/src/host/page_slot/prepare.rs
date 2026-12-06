use std::time::Duration;

use bevy::ecs::schedule::ApplyDeferred;
use bevy::prelude::*;
use vmux_ecs::page::{HostsPage, PageReady};
use vmux_ecs::{PageMetadata, PageNavigation, PagePresented};

use crate::cef::Browser;
use crate::hosted_page::{
    SurfaceHandoff, SurfaceHandoffFailed, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady,
};
use crate::presentation::Projection;

use super::SlotStep;
use super::state::{AckKind, Current, SurfaceOpacity, Transition};

pub(super) struct PreparePlugin;

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (prepare, ApplyDeferred).chain().in_set(SlotStep::Prepare),
        );
    }
}

fn prepare(
    handoffs: Query<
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
    currents: Query<&Current>,
    children: Query<&Children>,
    metadata: Query<&PageMetadata>,
    surfaces: Query<(), With<Browser>>,
    hosted: Query<(), With<HostsPage>>,
    presentation: Projection,
    navigations: Query<&PageNavigation>,
    mut commands: Commands,
) {
    for (incoming, handoff, parent, ready, painted, native_presented, presented, failed) in
        &handoffs
    {
        let stack = parent.parent();
        if !navigations
            .get(stack)
            .is_ok_and(|navigation| handoff.matches(navigation))
        {
            continue;
        }
        let previous_stack = presentation.retained(stack);
        let (current, pending, committed) = resolve_slot_metadata(
            stack,
            incoming,
            handoff,
            previous_stack,
            &currents,
            &children,
            &metadata,
            &surfaces,
        );
        let mut transition =
            Transition::new(handoff.navigation(), incoming, Duration::from_secs(10));
        transition.previous = handoff.previous().to_vec();
        if let Some(current) = current
            && current != incoming
            && !transition.previous.contains(&current)
        {
            transition.previous.push(current);
        }
        if failed {
            transition.acknowledge(AckKind::Failed);
        } else {
            if ready {
                transition.acknowledge(AckKind::Loaded);
            }
            if painted {
                transition.acknowledge(AckKind::Painted);
            }
            if Transition::surface_presented(hosted.contains(incoming), native_presented, presented)
            {
                transition.acknowledge(AckKind::Presented);
            }
        }
        commands
            .entity(stack)
            .insert((Current::new(current, committed), transition, pending));
        commands
            .entity(incoming)
            .try_insert(SurfaceOpacity(1.0))
            .try_remove::<SurfaceTransitionReady>();
        if let Some(current) = current
            && current != incoming
        {
            commands.entity(current).try_insert(SurfaceOpacity(1.0));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_slot_metadata(
    stack: Entity,
    incoming: Entity,
    handoff: &SurfaceHandoff,
    previous_stack: Option<Entity>,
    currents: &Query<&Current>,
    children: &Query<&Children>,
    metadata: &Query<&PageMetadata>,
    surfaces: &Query<(), With<Browser>>,
) -> (Option<Entity>, PageMetadata, PageMetadata) {
    let current = currents
        .get(stack)
        .ok()
        .and_then(Current::surface)
        .or_else(|| handoff.retain_visible().then_some(incoming))
        .or_else(|| {
            handoff
                .previous()
                .iter()
                .copied()
                .find(|surface| surfaces.contains(*surface))
        })
        .or_else(|| previous_stack.and_then(|stack| currents.get(stack).ok()?.surface()))
        .or_else(|| {
            let previous = previous_stack?;
            children
                .get(previous)
                .ok()?
                .iter()
                .find(|surface| surfaces.contains(*surface))
        });
    let pending = metadata
        .get(incoming)
        .ok()
        .cloned()
        .or_else(|| metadata.get(stack).ok().cloned())
        .unwrap_or_default();
    let committed = handoff
        .fallback()
        .cloned()
        .or_else(|| {
            current
                .filter(|surface| *surface != incoming)
                .and_then(|surface| metadata.get(surface).ok().cloned())
        })
        .or_else(|| {
            currents
                .get(stack)
                .ok()
                .filter(|current| !current.metadata().url.is_empty())
                .map(|current| current.metadata().clone())
        })
        .or_else(|| {
            previous_stack.and_then(|stack| {
                currents
                    .get(stack)
                    .ok()
                    .filter(|current| !current.metadata().url.is_empty())
                    .map(|current| current.metadata().clone())
            })
        })
        .or_else(|| previous_stack.and_then(|stack| metadata.get(stack).ok().cloned()))
        .or_else(|| {
            metadata
                .get(stack)
                .ok()
                .filter(|current| !current.url.is_empty() && current.url != pending.url)
                .cloned()
        })
        .or_else(|| current.and_then(|surface| metadata.get(surface).ok().cloned()))
        .unwrap_or_default();
    (current, pending, committed)
}
